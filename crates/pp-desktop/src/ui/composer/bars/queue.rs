use std::cell::Cell;
use std::rc::Rc;

use pp_protocol::types::{ConversationId, EditableDraft, InboxItem, UploadedAttachment};
use pp_state::{AppAction, SendMode};
use rune::{Color, Cursor, El, Tx, WakeKey, col, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, PendingAttachment};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::worker::BackendCommand;

use super::super::{dismiss_icon_button, mode_badge, parse_send_mode, single_line_preview};

/// Confirmation window in seconds for queued-message Interrupt (`web/composer.js:262-266, 609`).
pub(crate) const QUEUE_INTERRUPT_CONFIRM_SECS: f64 = 4.0;

/// Keyed wake handle for expiring an armed queued-message Interrupt confirmation.
const QUEUE_INTERRUPT_WAKE_KEY: WakeKey = WakeKey::new(0x5155_4555_494E);

/// What Interrupt does to a waiting queued message (`QUEUED_INTERRUPT_HINT` in `web/composer.js:260`).
const QUEUED_INTERRUPT_HINT: &str =
    "Stop the run now and send this; other queued messages stay queued.";

thread_local! {
    /// Render-side mirror of `DesktopState::queue_interrupt_pending` for the legacy 4-arg
    /// [`render_queued_inbox_strip`] called from `ui/composer/mod.rs`. Once `composer/mod.rs`
    /// switches to [`render_queued_inbox_strip_for_state`], this mirror can go.
    static QUEUE_INTERRUPT_MIRROR: Cell<Option<(ConversationId, u64)>> = const { Cell::new(None) };
    static QUEUE_INTERRUPT_GEN: Rc<Cell<u64>> = Rc::new(Cell::new(0));
}

fn sync_interrupt_mirror(pending: Option<(ConversationId, u64, f64)>) {
    let key = pending.map(|(cid, sid, _)| (cid, sid));
    if QUEUE_INTERRUPT_MIRROR.replace(key) != key {
        QUEUE_INTERRUPT_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    }
}

fn mirror_is_interrupt_pending(room_id: ConversationId, submission_id: u64) -> bool {
    QUEUE_INTERRUPT_GEN.with(rune::memo::track_generation);
    QUEUE_INTERRUPT_MIRROR.get() == Some((room_id, submission_id))
}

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
        sync_interrupt_mirror(None);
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

    /// Advances queued-Interrupt confirmation expiry on logical clock `now`.
    ///
    /// Wiring hook for `main.rs::poll` (outside B1-07d owned files).
    #[allow(dead_code)]
    pub(crate) fn tick_queue_interrupt(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.now_secs = now;
        let changed = self.prune_expired_queue_interrupt();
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
            sync_interrupt_mirror(None);
            self.dispatch(AppAction::MoveQueued {
                id: room_id,
                submission_id,
                mode: SendMode::Interrupt,
            });
            true
        } else {
            let pending = Some((room_id, submission_id, self.now_secs));
            self.queue_interrupt_pending = pending;
            sync_interrupt_mirror(pending);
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
            sync_interrupt_mirror(None);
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

        if !draft.text.is_empty() {
            let on_screen = self.app.active_session == Some(conv_id);
            if !on_screen {
                let next = match self.app.drafts.get(&conv_id) {
                    Some(existing) if !existing.trim().is_empty() => {
                        format!("{}\n\n{existing}", draft.text)
                    }
                    _ => draft.text,
                };
                self.app.drafts.insert(conv_id, next);
            } else if self.composer_edit.text.trim().is_empty() {
                self.composer_edit.replace_text(&draft.text);
                self.app.set_active_draft(self.composer_edit.text.clone());
            } else {
                let added = format!("{}\n\n", draft.text);
                self.composer_edit.set_selection(0, 0);
                self.composer_edit.insert(&added);
                self.composer_edit
                    .set_selection(draft.text.len(), draft.text.len());
                self.app.set_active_draft(self.composer_edit.text.clone());
            }
        }
        self.save_prefs();
    }
}

pub(crate) fn render_queued_inbox_strip(
    room_id: ConversationId,
    inbox: &[InboxItem],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    render_queued_inbox_strip_inner(room_id, inbox, None, k, t)
}

/// Renders the queued inbox strip reading armed-Interrupt state directly from [`DesktopState`].
///
/// Wiring hook for `ui/composer/mod.rs` (outside B1-07d owned files).
#[allow(dead_code)]
pub(crate) fn render_queued_inbox_strip_for_state(
    s: &DesktopState,
    room_id: ConversationId,
    inbox: &[InboxItem],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    render_queued_inbox_strip_inner(room_id, inbox, Some(s), k, t)
}

fn render_queued_inbox_strip_inner(
    room_id: ConversationId,
    inbox: &[InboxItem],
    state: Option<&DesktopState>,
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
        let confirming = match state {
            Some(s) => s.is_queue_interrupt_pending(room_id, submission_id),
            None => mirror_is_interrupt_pending(room_id, submission_id),
        };
        let raw_preview = item
            .text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| item.summary.as_deref().filter(|s| !s.trim().is_empty()))
            .or_else(|| item.label.as_deref().filter(|s| !s.trim().is_empty()))
            .unwrap_or("Queued message");
        let preview = single_line_preview(raw_preview, "Queued message");

        let edit_btn = row()
            .key(format!("inbox-edit-{submission_id}"))
            .role("button")
            .label("Edit queued message")
            .help("Take it back into the message box to change it")
            .cursor(Cursor::Pointer)
            .hit()
            .items_center()
            .px(5.0)
            .py(2.0)
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(k.c.hover)
            .on_press(move |s: &mut DesktopState| {
                s.edit_queued_message(room_id, submission_id);
            })
            .child(text("Edit").font(k.ty.small).color(t.muted));

        let move_btn = row()
            .key(format!("inbox-cycle-{submission_id}"))
            .role("button")
            .label(format!("Switch queued mode to {toggle_label}"))
            .help(toggle_help)
            .cursor(Cursor::Pointer)
            .hit()
            .items_center()
            .px(5.0)
            .py(2.0)
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(k.c.hover)
            .on_press(move |s: &mut DesktopState| {
                s.dispatch(AppAction::MoveQueued {
                    id: room_id,
                    submission_id,
                    mode: toggle_mode,
                });
            })
            .child(text(toggle_label).font(k.ty.small).color(t.muted));

        let interrupt_btn = row()
            .key(format!("inbox-interrupt-{submission_id}"))
            .role("button")
            .label(if confirming {
                "Interrupt now?"
            } else {
                "Interrupt now"
            })
            .help(if confirming {
                "Tap again to stop the run and send now."
            } else {
                QUEUED_INTERRUPT_HINT
            })
            .cursor(Cursor::Pointer)
            .hit()
            .items_center()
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
            .on_press(move |s: &mut DesktopState, tx: &mut Tx| {
                s.press_queue_interrupt(room_id, submission_id, Some(tx));
            })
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
            );

        strip = strip.child(
            row()
                .key(format!("inbox-row-{submission_id}"))
                .w_full()
                .items_center()
                .gap(4.0)
                .px(6.0)
                .py(3.0)
                .radius(t.r_row)
                .fill(t.well)
                .child(mode_badge(current_mode, k, t))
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
                .child(dismiss_icon_button(
                    format!("inbox-withdraw-{submission_id}"),
                    "Withdraw queued message",
                    k,
                    t,
                    move |s: &mut DesktopState| {
                        s.dispatch(AppAction::Withdraw {
                            id: room_id,
                            submission_id,
                        });
                    },
                )),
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

    use super::sync_interrupt_mirror;

    struct MirrorGuard;
    impl MirrorGuard {
        fn new() -> Self {
            sync_interrupt_mirror(None);
            Self
        }
    }
    impl Drop for MirrorGuard {
        fn drop(&mut self) {
            sync_interrupt_mirror(None);
        }
    }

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
        let _guard = MirrorGuard::new();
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
        let _guard = MirrorGuard::new();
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
        let _guard = MirrorGuard::new();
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
}
