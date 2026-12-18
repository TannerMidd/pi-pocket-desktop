use pp_protocol::types::{ConversationId, EditableDraft, InboxItem, UploadedAttachment};
use pp_state::{AppAction, SendMode};
use rune::{Color, Cursor, El, Tx, WakeKey, col, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::{DesktopState, PendingAttachment};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};
use crate::worker::BackendCommand;

use super::super::{
    mode_badge, parse_send_mode, queue_author_label, single_line_preview, strip_from_prefix,
};

/// Confirmation window in seconds for queued-message Interrupt (`web/composer.js:262-266, 609`).
pub(crate) const QUEUE_INTERRUPT_CONFIRM_SECS: f64 = 4.0;

/// Keyed wake handle for expiring an armed queued-message Interrupt confirmation.
const QUEUE_INTERRUPT_WAKE_KEY: WakeKey = WakeKey::new(0x5155_4555_494E);

/// What Interrupt does to a waiting queued message (`QUEUED_INTERRUPT_HINT` in `web/composer.js:260`).
const QUEUED_INTERRUPT_HINT: &str =
    "Stop the run now and send this; other queued messages stay queued.";

fn is_within_confirm_window(now: f64, armed_at: f64) -> bool {
    let elapsed = now - armed_at;
    elapsed.is_finite() && (0.0..QUEUE_INTERRUPT_CONFIRM_SECS).contains(&elapsed)
}

impl DesktopState {
    /// Returns `true` if `(room_id, submission_id)` has an active queued-Interrupt confirmation
    /// within the 4 s window.
    pub(crate) fn is_queue_interrupt_pending(
        &self,
        room_id: ConversationId,
        submission_id: u64,
    ) -> bool {
        self.queue_interrupt_pending.is_some_and(|(cid, sid, armed_at)| {
            cid == room_id
                && sid == submission_id
                && is_within_confirm_window(self.now_secs, armed_at)
        })
    }

    /// Clears an armed queued-Interrupt confirmation if its 4 s window has expired.
    pub(crate) fn prune_expired_queue_interrupt(&mut self) -> bool {
        let Some((_, _, armed_at)) = self.queue_interrupt_pending else {
            return false;
        };
        if is_within_confirm_window(self.now_secs, armed_at) {
            return false;
        }
        self.queue_interrupt_pending = None;
        true
    }

    fn schedule_queue_interrupt_wake(&self, tx: &mut Tx) {
        match self.queue_interrupt_pending {
            Some((_, _, armed_at)) if armed_at.is_finite() => {
                tx.wake_at_key(
                    QUEUE_INTERRUPT_WAKE_KEY,
                    armed_at + QUEUE_INTERRUPT_CONFIRM_SECS,
                );
            }
            _ => tx.cancel_wake(QUEUE_INTERRUPT_WAKE_KEY),
        }
    }

    /// Advances queued-Interrupt confirmation expiry on logical clock `now` and resets an unused
    /// `SendMode::Interrupt` back to `SendMode::Steer` when the active room becomes idle.
    pub(crate) fn tick_queue_interrupt(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.now_secs = now;
        let mut changed = self.prune_expired_queue_interrupt();
        if self.reset_interrupt_if_idle() {
            changed = true;
        }
        self.schedule_queue_interrupt_wake(tx);
        changed
    }

    /// Handles a press on a queued message's Interrupt button (P-143):
    /// - First press arms "Interrupt now?" for 4 s and sends no command.
    /// - Second press within 4 s clears the arming and dispatches
    ///   `AppAction::MoveQueued { id, submission_id, mode: SendMode::Interrupt }`.
    /// - A press after 4 s re-arms instead of interrupting.
    pub(crate) fn press_queue_interrupt(
        &mut self,
        room_id: ConversationId,
        submission_id: u64,
        tx: Option<&mut Tx>,
    ) -> bool {
        self.prune_expired_queue_interrupt();
        let dispatched = if self.is_queue_interrupt_pending(room_id, submission_id) {
            self.queue_interrupt_pending = None;
            self.dispatch(AppAction::MoveQueued {
                id: room_id,
                submission_id,
                mode: SendMode::Interrupt,
            });
            true
        } else {
            self.queue_interrupt_pending = Some((room_id, submission_id, self.now_secs));
            false
        };
        if let Some(tx) = tx {
            self.schedule_queue_interrupt_wake(tx);
        }
        dispatched
    }

    /// Takes a queued message back into the composer box (`Edit`, P-144).
    pub(crate) fn edit_queued_message(&mut self, room_id: ConversationId, submission_id: u64) {
        if self
            .queue_interrupt_pending
            .is_some_and(|(cid, sid, _)| cid == room_id && sid == submission_id)
        {
            self.queue_interrupt_pending = None;
        }
        if !self.app.demo_mode && self.cmd_tx.is_some() {
            self.send_command(BackendCommand::EditQueued {
                conv_id: room_id,
                submission_id,
            });
            return;
        }
        // Demo-mode fallback: remove from inbox and place back into composer.
        let taken = self.app.rooms.get_mut(&room_id).and_then(|room| {
            let idx = room.inbox.iter().position(|item| item.id == submission_id)?;
            Some(room.inbox.remove(idx))
        });
        if let Some(item) = taken {
            let text = item.text.unwrap_or_default();
            self.apply_taken_back_draft(
                room_id,
                EditableDraft {
                    text,
                    attachments: Vec::new(),
                },
            );
        }
    }

    /// Places a queued or held message returned by the server back into `conv_id`'s composer
    /// (above any existing draft, preserving any attachments returned, P-144 / P-145).
    pub(crate) fn apply_taken_back_draft(
        &mut self,
        conv_id: ConversationId,
        draft: EditableDraft,
    ) {
        if !draft.attachments.is_empty() {
            let mut restored = Vec::with_capacity(draft.attachments.len());
            for att in draft.attachments {
                let local_id = self.next_attachment_id;
                self.next_attachment_id = self.next_attachment_id.saturating_add(1);
                let uploaded = UploadedAttachment {
                    path: att.path,
                    name: att.name.clone(),
                    mime: att.mime.clone(),
                    size: att.size,
                };
                restored.push(PendingAttachment {
                    local_id,
                    filename: att.name,
                    mime: att.mime,
                    size: att.size,
                    uploading: false,
                    error: None,
                    uploaded: Some(uploaded),
                    preview_key: None,
                });
            }
            let list = self.pending_attachments.of_mut(conv_id);
            let existing = std::mem::replace(list, restored);
            list.extend(existing);
        }

        let clean_text = strip_from_prefix(&draft.text).to_string();
        let on_screen = self.app.active_session == Some(conv_id);
        if !clean_text.is_empty() {
            if !on_screen {
                let existing = self.draft_for(conv_id);
                let next = if !existing.trim().is_empty() {
                    format!("{clean_text}\n\n{existing}")
                } else {
                    clean_text
                };
                self.set_draft_for(conv_id, next);
            } else if self.composer_edit.text.trim().is_empty() {
                self.composer_edit.replace_text(&clean_text);
                self.set_active_draft(self.composer_edit.text.clone());
            } else {
                let added = format!("{clean_text}\n\n");
                self.composer_edit.set_selection(0, 0);
                self.composer_edit.insert(&added);
                self.set_active_draft(self.composer_edit.text.clone());
            }
        }
        if on_screen {
            let end = self.composer_edit.text.len();
            self.composer_edit.set_selection(end, end);
            self.composer_edit.focused = true;
        }
        self.save_prefs();
    }
}

/// Renders the queued inbox strip reading armed-Interrupt state directly from [`DesktopState`].
pub(crate) fn render_queued_inbox_strip_for_state(
    s: &DesktopState,
    room_id: ConversationId,
    inbox: &[InboxItem],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut strip = col()
        .key("composer-inbox-strip")
        .w_full()
        .gap(4.0)
        .px(10.0)
        .py(6.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair);

    for item in inbox {
        let submission_id = item.id;
        let current_mode = parse_send_mode(&item.mode);
        let toggle_mode = if current_mode == SendMode::Steer {
            SendMode::FollowUp
        } else {
            SendMode::Steer
        };
        let (toggle_label, toggle_help) = match toggle_mode {
            SendMode::Steer => ("Steer", "Send between steps"),
            SendMode::FollowUp | SendMode::Interrupt => ("Queue", "Send after this run"),
        };
        let confirming = s.is_queue_interrupt_pending(room_id, submission_id);
        let raw_preview = item
            .text
            .as_deref()
            .map(strip_from_prefix)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| item.summary.as_deref().filter(|s| !s.trim().is_empty()))
            .or_else(|| item.label.as_deref().filter(|s| !s.trim().is_empty()))
            .unwrap_or("Queued message");
        let preview = single_line_preview(raw_preview, "Queued message");
        let author = queue_author_label(s, item.by.as_deref(), item.name.as_deref());

        let edit_body = kit_focus_ring(
            row()
                .key(format!("inbox-edit-{submission_id}"))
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
        let edit_btn = headless::Button::new(edit_body)
            .label("Edit queued message")
            .press_on_return(true)
            .on_press(move |s: &mut DesktopState, tx: &mut Tx| {
                s.edit_queued_message(room_id, submission_id);
                tx.focus_in("composer-card", "input", false);
            })
            .build();

        let move_btn = sheet_button(
            row()
                .key(format!("inbox-cycle-{submission_id}"))
                .help(toggle_help)
                .center()
                .min_w(24.0)
                .min_h(24.0)
                .px(5.0)
                .py(2.0)
                .radius(t.r_row)
                .fill(Color::TRANSPARENT)
                .hover_fill(k.c.hover)
                .child(text(toggle_label).font(k.ty.small).color(t.muted)),
            format!("{toggle_label}, switch queued mode"),
            false,
            k,
            move |s: &mut DesktopState| {
                s.dispatch(AppAction::MoveQueued {
                    id: room_id,
                    submission_id,
                    mode: toggle_mode,
                });
            },
        );

        let interrupt_label = if confirming {
            "Interrupt now?"
        } else {
            "Interrupt now"
        };
        let interrupt_body = kit_focus_ring(
            row()
                .key(format!("inbox-interrupt-{submission_id}"))
                .help(if confirming {
                    "Tap again to stop the run and send now."
                } else {
                    QUEUED_INTERRUPT_HINT
                })
                .cursor(Cursor::Pointer)
                .hit()
                .center()
                .min_w(24.0)
                .min_h(24.0)
                .px(5.0)
                .py(2.0)
                .radius(t.r_row)
                .fill(if confirming {
                    t.err_soft
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if confirming {
                    t.err.alpha(0.24)
                } else {
                    k.c.hover
                })
                .border(
                    if confirming { 1.0 } else { 0.0 },
                    if confirming {
                        t.err.alpha(0.45)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .child(
                    text(if confirming {
                        "Interrupt now?"
                    } else {
                        "Interrupt"
                    })
                    .font(if confirming {
                        k.ty.small_medium
                    } else {
                        k.ty.small
                    })
                    .color(if confirming { t.err } else { t.warn }),
                ),
            k,
        );
        let interrupt_btn = headless::Button::new(interrupt_body)
            .label(interrupt_label)
            .press_on_return(true)
            .on_press(move |s: &mut DesktopState, tx: &mut Tx| {
                s.press_queue_interrupt(room_id, submission_id, Some(tx));
            })
            .build();

        let withdraw_btn = sheet_button(
            row()
                .key(format!("inbox-withdraw-{submission_id}"))
                .help("Withdraw: Pi will not get it")
                .center()
                .size(24.0, 24.0)
                .radius(t.r_row)
                .fill(Color::TRANSPARENT)
                .hover_fill(k.c.hover)
                .child(icons::svg(&icons::CLOSE, 12.0, t.muted).a11y_hidden()),
            "Withdraw queued message",
            false,
            k,
            move |s: &mut DesktopState| {
                s.dispatch(AppAction::Withdraw {
                    id: room_id,
                    submission_id,
                });
            },
        );

        let mut item_row = row()
            .key(format!("inbox-row-{submission_id}"))
            .w_full()
            .items_center()
            .gap(4.0)
            .px(6.0)
            .py(3.0)
            .radius(t.r_row)
            .fill(t.well)
            .child(mode_badge(current_mode, k, t));

        if let Some(author) = author {
            item_row = item_row.child(
                text(author)
                    .font(k.ty.small)
                    .color(t.muted)
                    .max_w(96.0)
                    .truncate(),
            );
        }

        strip = strip.child(
            item_row
                .child(
                    text(preview)
                        .font(k.ty.text_xsmall)
                        .color(t.body)
                        .truncate()
                        .grow(1.0)
                        .fluid(),
                )
                .child(edit_btn)
                .child(move_btn)
                .child(interrupt_btn)
                .child(withdraw_btn),
        );
    }

    strip
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{EditableDraft, InboxItem};
    use pp_state::{AppAction, ConnectionStatus, SendMode};
    use rune::{Cx, El, Env, Runtime, col};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::composer::render_composer;
    use crate::worker::BackendCommand;

    fn composer_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let room = s.app.active_room().expect("active room");
        col()
            .key("test-queue-root")
            .w_full()
            .child(render_composer(s, room, &k))
    }

    fn element_text_inside(rt: &Runtime<DesktopState>, key: &str) -> String {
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
    }

    fn queue_runtime(
        mode: &str,
        now_secs: f64,
    ) -> (
        Runtime<DesktopState>,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:1".into(),
        };
        st.now_secs = now_secs;
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = true;
        room.inbox = vec![InboxItem {
            id: 401,
            mode: mode.into(),
            by: Some("u-tanner".into()),
            name: Some("Tanner".into()),
            text: Some("Check the build output".into()),
            label: None,
            summary: None,
        }];
        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        (rt, rx)
    }

    fn drain_cmds(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn b107d_p143_queued_interrupt_requires_second_press_within_4s() {
        let (mut rt, mut rx) = queue_runtime("followUp", 10.0);
        drain_cmds(&mut rx);

        assert_eq!(element_text_inside(&rt, "inbox-interrupt-401"), "Interrupt");

        // First press arms "Interrupt now?" and sends no MoveQueued command.
        rt.click("inbox-interrupt-401");
        rt.frame(0.5);
        let cmds = drain_cmds(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::MoveQueued { .. }))),
            "first Interrupt press must not send MoveQueued: {cmds:?}"
        );
        assert_eq!(
            element_text_inside(&rt, "inbox-interrupt-401"),
            "Interrupt now?"
        );
        assert_no_horizontal_overflow(&rt, "composer-inbox-strip", "queue bar armed at 640");

        // Second press within 4 s sends MoveQueued(Interrupt) and disarms.
        rt.state.now_secs = 12.5;
        rt.click("inbox-interrupt-401");
        rt.frame(1.0);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::MoveQueued {
                    id: 101,
                    submission_id: 401,
                    mode: SendMode::Interrupt,
                })
            )),
            "second Interrupt press within 4 s must send MoveQueued(Interrupt): {cmds:?}"
        );
        assert_eq!(element_text_inside(&rt, "inbox-interrupt-401"), "Interrupt");

        // Arm again at t = 20.0, then press at t = 24.5 (> 4 s): must NOT send; re-arms.
        rt.state.now_secs = 20.0;
        rt.click("inbox-interrupt-401");
        rt.frame(1.5);
        drain_cmds(&mut rx);

        rt.state.now_secs = 24.5;
        rt.click("inbox-interrupt-401");
        rt.frame(2.0);
        let cmds = drain_cmds(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::MoveQueued { .. }))),
            "press after > 4 s must not send MoveQueued: {cmds:?}"
        );
        assert_eq!(
            rt.state.queue_interrupt_pending,
            Some((101, 401, 24.5)),
            "expired press must re-arm at the new timestamp"
        );
    }

    #[test]
    fn b107d_p144_queue_bar_renders_edit_button_and_dispatches_edit_queued() {
        let (mut rt, mut rx) = queue_runtime("steer", 10.0);
        drain_cmds(&mut rx);

        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("inbox-edit-401")),
            "queue bar item must render an Edit button"
        );
        assert_no_horizontal_overflow(&rt, "composer-inbox-strip", "queue bar at 640");

        rt.click("inbox-edit-401");
        rt.frame(2.5);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::EditQueued {
                    conv_id: 101,
                    submission_id: 401,
                }
            )),
            "Edit button must send EditQueued: {cmds:?}"
        );
    }

    #[test]
    fn b107d_p144_taken_back_text_inserts_above_existing_draft() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.composer_edit.replace_text("new draft");
        st.app.set_active_draft("new draft".into());

        st.apply_taken_back_draft(
            101,
            EditableDraft {
                text: "edited queued message".into(),
                attachments: Vec::new(),
            },
        );
        assert_eq!(st.composer_edit.text, "edited queued message\n\nnew draft");
        assert_eq!(
            st.app.active_draft(),
            "edited queued message\n\nnew draft"
        );
    }

    #[test]
    fn b107d_p143_queue_bar_fits_narrow_width_even_when_armed() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.now_secs = 10.0;
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = true;
        room.inbox = vec![InboxItem {
            id: 401,
            mode: "followUp".into(),
            by: Some("u-tanner".into()),
            name: Some("Tanner".into()),
            text: Some(
                "A very long queued message that must truncate cleanly at narrow widths without pushing buttons out"
                    .into(),
            ),
            label: None,
            summary: None,
        }];
        let mut rt = Runtime::new(st, composer_view, (360.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        assert_no_horizontal_overflow(&rt, "composer-inbox-strip", "queue bar idle at 360");
        rt.click("inbox-interrupt-401");
        rt.frame(2.5);
        assert_eq!(
            element_text_inside(&rt, "inbox-interrupt-401"),
            "Interrupt now?"
        );
        assert_no_horizontal_overflow(&rt, "composer-inbox-strip", "queue bar armed at 360");
    }

    #[test]
    fn sb03_queue_bar_strips_from_prefix_shows_author_and_fits_narrow() {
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
            room.live.busy = true;
            room.inbox = vec![
                InboxItem {
                    id: 501,
                    mode: "steer".into(),
                    by: Some("u-tanner".into()),
                    name: Some("Owner".into()),
                    text: Some("[from: Owner] SW-B queued msg 1".into()),
                    label: None,
                    summary: None,
                },
                InboxItem {
                    id: 502,
                    mode: "followUp".into(),
                    by: Some("u-alex".into()),
                    name: Some("Alex Rivera".into()),
                    text: Some("[from: Alex Rivera] Ship the fix".into()),
                    label: None,
                    summary: None,
                },
            ];
            st
        };

        for width in [640.0, 360.0] {
            let mut rt = Runtime::new(
                make_state(),
                composer_view,
                (width, 400.0),
                Env::new(true, 1.0),
            );
            for step in 0..4 {
                rt.frame(step as f64 * 0.5);
            }
            let own_row = element_text_inside(&rt, "inbox-row-501");
            let other_row = element_text_inside(&rt, "inbox-row-502");
            assert!(
                !own_row.contains("[from:"),
                "queued own row must strip [from: ...] prefix: {own_row:?}"
            );
            assert!(
                own_row.contains("SW-B queued msg 1"),
                "queued own row must keep message body: {own_row:?}"
            );
            assert!(
                own_row.contains("· you"),
                "queued own row must show web author label `· you`: {own_row:?}"
            );
            assert!(
                !other_row.contains("[from:"),
                "queued other row must strip [from: ...] prefix: {other_row:?}"
            );
            assert!(
                other_row.contains("Ship the fix"),
                "queued other row must keep message body: {other_row:?}"
            );
            assert!(
                other_row.contains("· Alex Rivera"),
                "queued other row must show web author label `· Alex Rivera`: {other_row:?}"
            );
            assert_no_horizontal_overflow(
                &rt,
                "composer-inbox-strip",
                &format!("queue bar with author at {width}"),
            );
        }
    }

    #[test]
    fn sb03_edit_queued_strips_from_prefix() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = true;
        room.inbox = vec![InboxItem {
            id: 501,
            mode: "steer".into(),
            by: Some("u-tanner".into()),
            name: Some("Owner".into()),
            text: Some("[from: Owner] SW-B queued msg 1".into()),
            label: None,
            summary: None,
        }];
        st.edit_queued_message(101, 501);
        assert_eq!(
            st.composer_edit.text, "SW-B queued msg 1",
            "Edit on queued message must not leave [from: Owner] prefix in composer"
        );

        // Also check direct apply_taken_back_draft if server/fixture ever returns prefixed text.
        st.composer_edit.clear();
        st.app.set_active_draft(String::new());
        st.apply_taken_back_draft(
            101,
            EditableDraft {
                text: "[from: Owner] Taken back text".into(),
                attachments: Vec::new(),
            },
        );
        assert_eq!(
            st.composer_edit.text, "Taken back text",
            "apply_taken_back_draft must strip [from: ...] prefix"
        );
    }

    #[test]
    fn sc03_edit_queued_focuses_composer_and_puts_caret_at_end() {
        use rune::{Key, KeyEvent, Mods};

        // 1. Demo-mode click on inbox-edit-<id>: focus + caret at end + typing works immediately.
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = true;
        room.inbox = vec![InboxItem {
            id: 601,
            mode: "followUp".into(),
            by: Some("u-tanner".into()),
            name: Some("Owner".into()),
            text: Some("[from: Owner] queued msg".into()),
            label: None,
            summary: None,
        }];
        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            !rt.state.composer_edit.focused,
            "composer starts unfocused before clicking Edit"
        );

        rt.click("inbox-edit-601");
        rt.frame(2.5);
        assert!(
            rt.state.composer_edit.focused,
            "SC-03: clicking Edit on a queued message must focus the composer input"
        );
        assert_eq!(rt.state.composer_edit.text, "queued msg");
        assert_eq!(
            (rt.state.composer_edit.anchor, rt.state.composer_edit.focus),
            ("queued msg".len(), "queued msg".len()),
            "SC-03: caret must sit at the end of the withdrawn text"
        );

        rt.key(KeyEvent {
            key: Key::Text("!".into()),
            mods: Mods::default(),
        });
        rt.frame(3.0);
        assert_eq!(
            rt.state.composer_edit.text, "queued msg!",
            "SC-03: typing immediately after Edit must append to the composer draft"
        );
        assert_eq!(rt.state.app.active_draft(), "queued msg!");

        // 2. Live-mode path: DraftTakenBack arrives asynchronously after Edit click.
        let (mut rt_live, mut rx_live) = queue_runtime("followUp", 10.0);
        drain_cmds(&mut rx_live);
        rt_live.click("inbox-edit-401");
        rt_live.frame(2.5);
        let cmds = drain_cmds(&mut rx_live);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::EditQueued {
                    conv_id: 101,
                    submission_id: 401
                }
            )),
            "live Edit click must dispatch EditQueued"
        );
        // Simulate focus being lost before the server responds, then DraftTakenBack arriving.
        rt_live.state.composer_edit.focused = false;
        rt_live.frame(3.0);
        rt_live.state.apply_taken_back_draft(
            101,
            EditableDraft {
                text: "[from: Owner] server queued".into(),
                attachments: Vec::new(),
            },
        );
        rt_live.frame(3.5);
        assert!(
            rt_live.state.composer_edit.focused,
            "SC-03: DraftTakenBack must focus the composer input"
        );
        rt_live.key(KeyEvent {
            key: Key::Text("?".into()),
            mods: Mods::default(),
        });
        rt_live.frame(4.0);
        assert_eq!(
            rt_live.state.composer_edit.text, "server queued?",
            "SC-03: typing after DraftTakenBack must append at end of composer draft"
        );
    }

    fn t127_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn t127_has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: rune::Color,
    ) -> bool {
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
                    && t127_color_close(*color, ring_color)
            )
        })
    }

    fn t127_tab_to_key(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) -> bool {
        for _ in 0..80 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.25;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(key) {
                return true;
            }
        }
        false
    }

    fn t127_tab_to_name_under(
        rt: &mut Runtime<DesktopState>,
        ancestor_key: &str,
        expected_name: &str,
        clock: &mut f64,
    ) -> bool {
        for _ in 0..80 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.25;
            rt.frame(*clock);
            let els = rt.elements();
            let descendants = t127_descendants(&els, ancestor_key);
            if descendants.iter().any(|&idx| {
                let e = &els[idx];
                e.focused
                    && e.accessible_name
                        .as_deref()
                        .or(e.label.as_deref())
                        .is_some_and(|n| n.starts_with(expected_name))
            }) {
                return true;
            }
        }
        false
    }

    fn t127_descendants(els: &[rune::ElementInfo], root_key: &str) -> Vec<usize> {
        let Some(root_idx) = els
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(root_key))
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (idx, e) in els.iter().enumerate() {
            if e.exiting {
                continue;
            }
            let mut cur = e.parent;
            while let Some(p) = cur {
                if p == root_idx {
                    out.push(idx);
                    break;
                }
                cur = els[p].parent;
            }
        }
        out
    }

    #[inline(never)]
    fn t127_check_queue_bar_buttons() -> Vec<String> {
        let mut failures = Vec::new();
        let (mut rt, mut rx) = queue_runtime("followUp", 10.0);
        let ring_color = build_kit_cached_for_state(&rt.state).c.border_focus;
        let mut clock = 2.0;

        let all_audit = rt.a11y_audit();
        let wrap_rect = crate::text_flow::check::rect_of(&rt, "composer-wrap");
        let strip_rect = crate::text_flow::check::rect_of(&rt, "composer-inbox-strip");
        println!(
            "T-127 queue-640 composer-wrap={wrap_rect:?} composer-inbox-strip={strip_rect:?} total_a11y_audit={}",
            all_audit.len()
        );
        if (wrap_rect[3] - 149.5).abs() > 4.0 {
            failures.push(format!(
                "queue-640 composer height {:.1} changed by more than 4 pt from baseline 149.5",
                wrap_rect[3]
            ));
        }
        for issue in &all_audit {
            println!("  queue-audit: {issue:?}");
        }

        let queue_keys = [
            "inbox-edit-401",
            "inbox-cycle-401",
            "inbox-interrupt-401",
            "inbox-withdraw-401",
        ];
        for issue in &all_audit {
            if issue
                .key
                .as_deref()
                .is_some_and(|k| queue_keys.contains(&k))
                && matches!(
                    issue.rule,
                    rune::A11yAuditRule::SmallTarget
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::LabelInNameMismatch
                )
            {
                failures.push(format!("queue-640: a11y_audit {issue:?}"));
            }
        }

        let els = rt.elements();
        for idx in t127_descendants(&els, "composer-inbox-strip") {
            let e = &els[idx];
            if e.role == "button" && !e.focusable {
                failures.push(format!(
                    "queue-640: button {:?} inside composer-inbox-strip is raw hit (focusable=false)",
                    e.key
                ));
            }
        }

        for (key, expected_prefix) in [
            ("inbox-edit-401", "Edit"),
            ("inbox-cycle-401", "Steer"),
            ("inbox-interrupt-401", "Interrupt"),
            ("inbox-withdraw-401", "Withdraw queued message"),
        ] {
            let Some(el) = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            else {
                failures.push(format!("queue-640: {key} missing"));
                continue;
            };
            println!(
                "  queue-el {key}: role={:?} focusable={} rect={:?} acc={:?} label={:?}",
                el.role, el.focusable, el.rect, el.accessible_name, el.label
            );
            if el.role != "button" {
                failures.push(format!("{key} role {:?} != \"button\"", el.role));
            }
            if !el.focusable {
                failures.push(format!("{key} must be focusable (Tab stop)"));
            }
            if el.rect[2] < 24.0 || el.rect[3] < 24.0 {
                failures.push(format!(
                    "{key} rect {:.1}x{:.1} is smaller than 24x24 pt",
                    el.rect[2], el.rect[3]
                ));
            }
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or("");
            if !name.starts_with(expected_prefix) {
                failures.push(format!(
                    "{key} name {name:?} must start with {expected_prefix:?}"
                ));
            }
        }

        // Tab to Edit -> focus ring + Enter dispatches EditQueued.
        drain_cmds(&mut rx);
        if !t127_tab_to_key(&mut rt, "inbox-edit-401", &mut clock) {
            failures.push(format!(
                "Tab must reach inbox-edit-401; focus = {:?}",
                rt.presented_focus_key()
            ));
        } else {
            clock += 0.25;
            if !t127_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused inbox-edit-401 must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            let cmds = drain_cmds(&mut rx);
            if !cmds.iter().any(|c| {
                matches!(
                    c,
                    BackendCommand::EditQueued {
                        conv_id: 101,
                        submission_id: 401
                    }
                )
            }) {
                failures.push(format!(
                    "Enter on inbox-edit-401 must dispatch EditQueued, got {cmds:?}"
                ));
            }
        }

        // Tab to Interrupt -> focus ring + Space arms, then Enter dispatches MoveQueued(Interrupt).
        drain_cmds(&mut rx);
        if !t127_tab_to_key(&mut rt, "inbox-interrupt-401", &mut clock) {
            failures.push(format!(
                "Tab must reach inbox-interrupt-401; focus = {:?}",
                rt.presented_focus_key()
            ));
        } else {
            clock += 0.25;
            if !t127_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused inbox-interrupt-401 must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Text(" ".into()),
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            if !rt.state.is_queue_interrupt_pending(101, 401) {
                failures.push("Space on inbox-interrupt-401 must arm Interrupt now?".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            let cmds = drain_cmds(&mut rx);
            if !cmds.iter().any(|c| {
                matches!(
                    c,
                    BackendCommand::App(AppAction::MoveQueued {
                        id: 101,
                        submission_id: 401,
                        mode: SendMode::Interrupt,
                    })
                )
            }) {
                failures.push(format!(
                    "Second press (Enter) on armed inbox-interrupt-401 must dispatch MoveQueued(Interrupt), got {cmds:?}"
                ));
            }
        }

        // Tab to Withdraw -> focus ring + Enter dispatches Withdraw.
        drain_cmds(&mut rx);
        if !t127_tab_to_key(&mut rt, "inbox-withdraw-401", &mut clock) {
            failures.push(format!(
                "Tab must reach inbox-withdraw-401; focus = {:?}",
                rt.presented_focus_key()
            ));
        } else {
            clock += 0.25;
            if !t127_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused inbox-withdraw-401 must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            let cmds = drain_cmds(&mut rx);
            if !cmds.iter().any(|c| {
                matches!(
                    c,
                    BackendCommand::App(AppAction::Withdraw {
                        id: 101,
                        submission_id: 401,
                    })
                )
            }) {
                failures.push(format!(
                    "Enter on inbox-withdraw-401 must dispatch Withdraw, got {cmds:?}"
                ));
            }
        }

        assert_no_horizontal_overflow(&rt, "composer-inbox-strip", "t127 queue bar at 640");
        failures
    }

    #[inline(never)]
    fn t127_check_plan_bar_buttons() -> Vec<String> {
        let mut failures = Vec::new();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:1".into(),
        };
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.plan = Some(pp_protocol::types::PlanState {
            on: true,
            by: Some("Tanner".into()),
            at: None,
        });
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, composer_view, (640.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        let mut clock = 2.0;

        let all_audit = rt.a11y_audit();
        let wrap_rect = crate::text_flow::check::rect_of(&rt, "composer-wrap");
        let plan_rect = crate::text_flow::check::rect_of(&rt, "composer-plan-bar");
        println!(
            "T-127 plan-640 composer-wrap={wrap_rect:?} composer-plan-bar={plan_rect:?} total_a11y_audit={}",
            all_audit.len()
        );
        if (wrap_rect[3] - 185.5).abs() > 4.0 {
            failures.push(format!(
                "plan-640 composer height {:.1} changed by more than 4 pt from baseline 185.5",
                wrap_rect[3]
            ));
        }
        for issue in &all_audit {
            println!("  plan-audit: {issue:?}");
        }

        let els = rt.elements();
        let plan_descendants = t127_descendants(&els, "composer-plan-bar");
        let plan_buttons: Vec<&rune::ElementInfo> = plan_descendants
            .iter()
            .map(|&idx| &els[idx])
            .filter(|e| e.role == "button")
            .collect();

        if plan_buttons.len() != 2 {
            failures.push(format!(
                "plan-640: expected 2 buttons inside composer-plan-bar, found {}",
                plan_buttons.len()
            ));
        }

        for expected_name in ["Turn off", "Approve plan"] {
            let Some(btn) = plan_buttons.iter().find(|e| {
                e.accessible_name
                    .as_deref()
                    .or(e.label.as_deref())
                    .is_some_and(|n| n.starts_with(expected_name))
            }) else {
                failures.push(format!("plan-640: button {expected_name:?} missing"));
                continue;
            };
            println!(
                "  plan-el {expected_name:?}: key={:?} role={:?} focusable={} rect={:?} acc={:?}",
                btn.key, btn.role, btn.focusable, btn.rect, btn.accessible_name
            );
            if !btn.focusable {
                failures.push(format!("plan-640: {expected_name:?} must be focusable"));
            }
            if btn.rect[2] < 24.0 || btn.rect[3] < 24.0 {
                failures.push(format!(
                    "plan-640: {expected_name:?} rect {:.1}x{:.1} is smaller than 24x24 pt (SmallTarget)",
                    btn.rect[2], btn.rect[3]
                ));
            }
        }

        // Check a11y_audit for any SmallTarget / FocusRoleMismatch / UnnamedControl / LabelInNameMismatch
        // anywhere in the plan-bar view (including unkeyed buttons in composer-plan-bar).
        let plan_keys: Vec<&str> = plan_buttons
            .iter()
            .filter_map(|e| e.key.as_deref())
            .collect();
        for issue in &all_audit {
            let matches_plan = issue.key.is_none()
                || issue
                    .key
                    .as_deref()
                    .is_some_and(|k| plan_keys.contains(&k) || k == "composer-plan-bar");
            if matches_plan
                && matches!(
                    issue.rule,
                    rune::A11yAuditRule::SmallTarget
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::LabelInNameMismatch
                )
            {
                failures.push(format!("plan-640: a11y_audit {issue:?}"));
            }
        }

        // Tab to Turn off -> focus ring + Enter dispatches SetPlan { on: false }.
        drain_cmds(&mut rx);
        if !t127_tab_to_name_under(&mut rt, "composer-plan-bar", "Turn off", &mut clock) {
            failures.push("Tab must reach plan bar Turn off button".into());
        } else {
            clock += 0.25;
            if !t127_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused plan bar Turn off must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            let cmds = drain_cmds(&mut rx);
            if !cmds.iter().any(|c| {
                matches!(
                    c,
                    BackendCommand::App(AppAction::SetPlan { id: 101, on: false })
                )
            }) {
                failures.push(format!(
                    "Enter on plan bar Turn off must dispatch SetPlan(false), got {cmds:?}"
                ));
            }
        }

        // Tab to Approve plan -> focus ring + Enter dispatches ApprovePlan.
        drain_cmds(&mut rx);
        if !t127_tab_to_name_under(&mut rt, "composer-plan-bar", "Approve plan", &mut clock) {
            failures.push("Tab must reach plan bar Approve plan button".into());
        } else {
            clock += 0.25;
            if !t127_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused plan bar Approve plan must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            let cmds = drain_cmds(&mut rx);
            if !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::ApprovePlan(101))))
            {
                failures.push(format!(
                    "Enter on plan bar Approve plan must dispatch ApprovePlan(101), got {cmds:?}"
                ));
            }
        }

        assert_no_horizontal_overflow(&rt, "composer-plan-bar", "t127 plan bar at 640");
        failures
    }

    #[inline(never)]
    fn t127_check_narrow_plan_and_queue_bars() -> Vec<String> {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = true;
        room.plan = Some(pp_protocol::types::PlanState {
            on: true,
            by: Some("Alex Rivera".into()),
            at: None,
        });
        room.inbox = vec![InboxItem {
            id: 801,
            mode: "followUp".into(),
            by: Some("u-tanner".into()),
            name: Some("Tanner".into()),
            text: Some("Narrow width check with queued message and plan bar".into()),
            label: None,
            summary: None,
        }];
        let mut rt = Runtime::new(st, composer_view, (360.0, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        assert_no_horizontal_overflow(&rt, "composer-plan-bar", "t127 plan bar at 360");
        assert_no_horizontal_overflow(&rt, "composer-inbox-strip", "t127 queue bar at 360");
        rt.a11y_audit()
            .into_iter()
            .filter(|i| {
                i.rule == rune::A11yAuditRule::SmallTarget
                    && i.key.as_deref() != Some("input")
            })
            .map(|i| format!("narrow-360: {i:?}"))
            .collect()
    }

    #[test]
    fn t127_x283_queue_and_plan_bar_buttons_pass_audit() {
        let mut failures = Vec::new();
        failures.extend(t127_check_queue_bar_buttons());
        failures.extend(t127_check_plan_bar_buttons());
        failures.extend(t127_check_narrow_plan_and_queue_bars());
        assert!(
            failures.is_empty(),
            "X-283 queue and plan bar audit failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }
}
