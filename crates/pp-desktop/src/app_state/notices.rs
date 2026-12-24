//! Floating notices (toasts): undo, hover, dismiss, and expiry; and the OS notifications of the
//! server's `embedder-notify` events.

use pp_protocol::types::{ConversationId, EmbedderNotifyEvent, NoticeLink};
use pp_state::{AppAction, InspectorTab, PeopleTab};
use rune::{Tx, WakeKey};

use super::DesktopState;
use crate::notify::{ClickTarget, NotifyClick, NotifyEvent, is_informational_completion};
use crate::ui::topbar::notices::{is_dismiss_notice, is_mark_read_notice};
use crate::worker::BackendCommand;

impl DesktopState {
    /// Keyed wake handle for auto-dismissing the active floating toast notice.
    const NOTICE_WAKE_KEY: WakeKey = WakeKey::new(0x4E4F_5449_4345);

    /// Records archived session IDs and pushes an auto-expiring `"Undo"` toast (7.0s TTL).
    pub fn record_undo_archive(&mut self, ids: Vec<ConversationId>) {
        if ids.is_empty() {
            return;
        }
        let count = ids.len();
        self.undo_archive_ids = ids;
        // The archive's Undo notice takes the place of a Dismiss's (`push_action_notice`).
        self.undo_dismiss_seen.clear();
        let msg = if count == 1 {
            "Archived 1 session".to_string()
        } else {
            format!("Archived {count} sessions")
        };
        self.app.push_action_notice("info", msg, "Undo");
    }

    /// Pauses or resumes the active notice countdown when hovered/unhovered, matching
    /// `holdNotice` in `pi-pocket/web/notices.js:49-67`.
    pub fn set_notice_hovered(&mut self, id: u64, hovered: bool, tx: &mut Tx) {
        if hovered {
            self.notice_hovered_id = Some(id);
            if self.notice_active_id == Some(id)
                && let Some(deadline) = self.notice_active_deadline.take()
                && let Some(n) = self.app.notices.iter_mut().find(|n| n.id == id)
            {
                n.remaining_secs = (deadline - self.now_secs).max(0.0);
            }
            tx.cancel_wake(Self::NOTICE_WAKE_KEY);
        } else if self.notice_hovered_id == Some(id) {
            self.notice_hovered_id = None;
            if let Some(n) = self.app.notices.iter_mut().find(|n| n.id == id) {
                n.remaining_secs = n.remaining_secs.max(pp_state::NOTICE_RESUME_MIN_SECS);
                let deadline = self.now_secs + n.remaining_secs;
                self.notice_active_id = Some(id);
                self.notice_active_deadline = Some(deadline);
                tx.wake_at_key(Self::NOTICE_WAKE_KEY, deadline);
            }
        }
    }

    /// Dismisses a single notice by ID and cleans up any associated Undo or timer state.
    pub fn dismiss_notice_by_id(&mut self, id: u64) {
        let undo_of = self
            .app
            .notices
            .iter()
            .find(|n| n.id == id && n.label.as_deref() == Some("Undo"))
            .map(|n| {
                (
                    is_mark_read_notice(&n.message),
                    is_dismiss_notice(&n.message),
                )
            });
        let dismissed_ext = self.app.notices.iter().find_map(|n| {
            if n.id == id
                && let Some(pp_state::UiNoticeAction::OpenInWebApp {
                    server_origin,
                    modules,
                }) = &n.action
            {
                Some((server_origin.clone(), modules.clone()))
            } else {
                None
            }
        });
        self.app.dismiss_notice(id);
        if let Some((server_origin, modules)) = dismissed_ext {
            crate::ext_ui::dismiss_unsupported_modules(self, server_origin.as_deref(), &modules);
        }
        match undo_of {
            Some((true, _)) => crate::ui::sidebar::clear_undo_mark_read(),
            Some((_, true)) => self.undo_dismiss_seen.clear(),
            Some(_) => self.undo_archive_ids.clear(),
            None => {}
        }
        if self.notice_hovered_id == Some(id) {
            self.notice_hovered_id = None;
        }
        if self.notice_active_id == Some(id) {
            self.notice_active_id = None;
            self.notice_active_deadline = None;
        }
    }

    /// Drops what the window keeps for the notices of a server it left: the Undo of an archive
    /// and of a "Mark all read", and the hover and countdown of a notice that is gone. The
    /// notices themselves go in [`pp_state::reset_server_scope`] (SC-01).
    pub(crate) fn forget_server_notices(&mut self) {
        self.undo_archive_ids.clear();
        self.undo_dismiss_seen.clear();
        crate::ui::sidebar::clear_undo_mark_read();
        if let Some(id) = self.notice_hovered_id
            && !self.app.notices.iter().any(|n| n.id == id)
        {
            self.notice_hovered_id = None;
        }
        if let Some(id) = self.notice_active_id
            && !self.app.notices.iter().any(|n| n.id == id)
        {
            self.notice_active_id = None;
            self.notice_active_deadline = None;
        }
    }

    /// Clears all active notices and associated Undo/timer state.
    pub fn clear_all_notices(&mut self) {
        let dismissed_ext: Vec<(Option<String>, Vec<String>)> = self
            .app
            .notices
            .iter()
            .filter_map(|n| match &n.action {
                Some(pp_state::UiNoticeAction::OpenInWebApp {
                    server_origin,
                    modules,
                }) => Some((server_origin.clone(), modules.clone())),
                _ => None,
            })
            .collect();
        self.app.clear_notices();
        for (server_origin, modules) in dismissed_ext {
            crate::ext_ui::dismiss_unsupported_modules(self, server_origin.as_deref(), &modules);
        }
        self.undo_archive_ids.clear();
        self.undo_dismiss_seen.clear();
        crate::ui::sidebar::clear_undo_mark_read();
        self.notice_hovered_id = None;
        self.notice_active_id = None;
        self.notice_active_deadline = None;
    }

    /// Follows a notice's link (e.g. a chat mention): dismisses the notice, switches to the
    /// linked session, and opens the requested inspector sheet (`"chat"` → People / Chat tab).
    pub fn open_notice_link(&mut self, notice_id: u64, link: NoticeLink) {
        if notice_id != 0 {
            self.dismiss_notice_by_id(notice_id);
        }
        self.select_session(link.conversation_id);
        match link.sheet.as_deref() {
            Some("chat") => {
                self.app.people_tab = PeopleTab::Chat;
                if self.app.inspector != InspectorTab::People {
                    self.open_inspector(InspectorTab::People);
                } else {
                    self.sync_notes_editor();
                }
            }
            Some("notes") => {
                self.app.people_tab = PeopleTab::Notes;
                if self.app.inspector != InspectorTab::People {
                    self.open_inspector(InspectorTab::People);
                } else {
                    self.sync_notes_editor();
                }
            }
            Some("pins") => {
                self.app.people_tab = PeopleTab::Pins;
                if self.app.inspector != InspectorTab::People {
                    self.open_inspector(InspectorTab::People);
                } else {
                    self.sync_notes_editor();
                }
            }
            Some("files") if self.app.inspector != InspectorTab::Files => {
                self.open_inspector(InspectorTab::Files);
            }
            Some("changes") if self.app.inspector != InspectorTab::Changes => {
                self.open_inspector(InspectorTab::Changes);
            }
            _ => {}
        }
    }

    /// Process the OS notification first, then decide whether to queue an in-app notice.
    pub(crate) fn on_embedder_notify(&mut self, notify: &EmbedderNotifyEvent) -> bool {
        self.sync_notify_clock();
        let local = pp_state::priority::local_now_ms();
        let now = self.app.seen_clock.server_now(local).unwrap_or(local);
        let event = NotifyEvent::from_embedder(notify, now).with_sessions(&self.app.sessions);
        let prefs = &self.app.notify_prefs;
        let verdict = self.notify.handle(&event, self.window_focused, prefs);
        verdict.is_news() && (prefs.in_app_completions || !is_informational_completion(notify))
    }

    /// The OS notifications follow the server clock of the session list: they start at the first
    /// `hello` (`seen_clock.since`), and start over on another server.
    fn sync_notify_clock(&mut self) {
        let since = self.app.seen_clock.since;
        if since == self.notify.connected_at() {
            return;
        }
        match (since, self.notify.connected_at()) {
            (Some(at), None) => self.notify.connected(at),
            (Some(at), Some(_)) => self.notify.server_changed(at),
            (None, _) => self.notify.disconnected(),
        }
    }

    /// Keeps the OS notifications in step with the app, once per `poll`: takes back what the
    /// person sees now (the open session, while the window has focus), answered approvals, and
    /// archived sessions; and tells the server whether the window is in view.
    pub fn tick_notify(&mut self) {
        self.sync_notify_clock();
        if self.notify_sessions_rev != self.app.sessions_rev {
            self.notify_sessions_rev = self.app.sessions_rev;
            self.notify.sweep(&self.app.sessions);
        }
        if self.window_focused
            && self.workspace_board.is_none()
            && let Some(cid) = self.app.active_session
        {
            self.notify.withdraw_conversation(cid);
        }
        self.report_visibility();
    }

    /// The window gained or lost focus (`App::on_focus`).
    pub fn set_window_focused(&mut self, focused: bool) {
        if self.window_focused != focused {
            self.window_focused = focused;
            self.peeks_focus_changed();
        }
        if !focused {
            self.on_window_blur_dictation();
        }
        self.tick_notify();
    }

    /// Tells the server whether this window is in view, once for each connection and change
    /// (web `reportVisibility`, `store.js`): the server shows the person away, and sends
    /// notifications only to a tab that is not in view (P-046). As the web, only a server with
    /// collaboration (`collab` 2) hears it.
    fn report_visibility(&mut self) {
        let Some(connection) = self.app.connection_id.clone() else {
            self.visibility_sent = None;
            return;
        };
        let collab = self
            .app
            .server_meta
            .extra
            .get("collab")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
            >= 2;
        let visible = self.window_focused;
        if !collab
            || self
                .visibility_sent
                .as_ref()
                .is_some_and(|(sent_to, sent)| *sent_to == connection && *sent == visible)
        {
            return;
        }
        self.visibility_sent = Some((connection, visible));
        self.send_command(BackendCommand::SetVisibility {
            tab: self.app.tab_id.clone(),
            visible,
        });
    }

    /// A click on one of the app's OS notifications (P-047): Allow or Deny answers its approval
    /// (X-31); a click on the notification itself opens what it is about.
    pub fn on_notify_click(&mut self, click: NotifyClick) {
        // The system took the notification away.
        self.notify.withdraw(&click.id);
        if let Some(widget) = click.id.strip_prefix(super::widget_panes::alerts::NOTICE) {
            self.show_pane(widget);
            return;
        }
        if let Some((approval_id, allow)) = click.answer() {
            self.dispatch(AppAction::RespondApproval { approval_id, allow });
            return;
        }
        match click.target() {
            ClickTarget::Session { id, chat } => self.open_notice_link(
                0,
                NoticeLink {
                    conversation_id: id,
                    sheet: chat.then(|| "chat".to_string()),
                },
            ),
            ClickTarget::Pip => {
                if !self.is_pip_shown() {
                    self.open_pip();
                }
            }
            ClickTarget::Home => {}
        }
    }

    /// Advances the front notice countdown on logical clock `now` and schedules the exact
    /// expiration wake via `tx.wake_at_key`. Returns `true` if any notice expired.
    pub fn tick_notices(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;

        for n in &mut self.app.notices {
            if n.created_at.is_none() {
                n.created_at = Some(now);
            }
        }

        // Clear stale hover/active IDs if the notice was evicted or dismissed externally
        if let Some(hid) = self.notice_hovered_id
            && !self.app.notices.iter().any(|n| n.id == hid)
        {
            self.notice_hovered_id = None;
        }
        if let Some(aid) = self.notice_active_id
            && !self.app.notices.iter().any(|n| n.id == aid)
        {
            self.notice_active_id = None;
            self.notice_active_deadline = None;
        }

        loop {
            let Some(front_id) = self.app.front_notice(self.notice_hovered_id).map(|n| n.id) else {
                self.notice_active_id = None;
                self.notice_active_deadline = None;
                tx.cancel_wake(Self::NOTICE_WAKE_KEY);
                return changed;
            };

            if self.notice_hovered_id == Some(front_id) {
                if self.notice_active_id == Some(front_id)
                    && let Some(deadline) = self.notice_active_deadline.take()
                    && let Some(n) = self.app.notices.iter_mut().find(|n| n.id == front_id)
                {
                    n.remaining_secs = (deadline - now).max(0.0);
                }
                tx.cancel_wake(Self::NOTICE_WAKE_KEY);
                return changed;
            }

            if self.notice_active_id == Some(front_id)
                && let Some(deadline) = self.notice_active_deadline
            {
                if now >= deadline - 1e-4 {
                    self.dismiss_notice_by_id(front_id);
                    changed = true;
                    continue;
                }
                if let Some(n) = self.app.notices.iter_mut().find(|n| n.id == front_id) {
                    n.remaining_secs = (deadline - now).max(0.0);
                }
                tx.wake_at_key(Self::NOTICE_WAKE_KEY, deadline);
                return changed;
            }

            // Pause any previously active notice that got preempted (e.g. by an Undo notice)
            if let Some(prev_id) = self.notice_active_id
                && prev_id != front_id
                && let Some(prev_dl) = self.notice_active_deadline.take()
                && let Some(prev) = self.app.notices.iter_mut().find(|n| n.id == prev_id)
            {
                prev.remaining_secs = (prev_dl - now).max(pp_state::NOTICE_RESUME_MIN_SECS);
            }

            let remaining = self
                .app
                .notices
                .iter()
                .find(|n| n.id == front_id)
                .map_or(pp_state::NOTICE_INFO_TTL_SECS, |n| n.remaining_secs);
            let deadline = now + remaining;
            self.notice_active_id = Some(front_id);
            self.notice_active_deadline = Some(deadline);
            tx.wake_at_key(Self::NOTICE_WAKE_KEY, deadline);
            return changed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t04_st22_open_notice_link_switches_session_and_opens_chat_tab() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let target_id = st
            .app
            .sessions
            .iter()
            .map(|s| s.id)
            .find(|id| Some(*id) != st.app.active_session)
            .expect("second demo session");
        st.app.inspector = InspectorTab::None;
        st.app.people_tab = PeopleTab::Notes;

        let link = NoticeLink {
            conversation_id: target_id,
            sheet: Some("chat".into()),
        };
        st.app
            .push_server_notice("info", "Ada mentioned you in the chat", Some(link.clone()));
        let notice_id = st.app.notices.last().expect("linked notice").id;
        assert_eq!(
            st.app.notices.last().unwrap().life_secs,
            pp_state::NOTICE_ACTION_TTL_SECS
        );

        st.open_notice_link(notice_id, link);

        assert_eq!(st.app.active_session, Some(target_id));
        assert_eq!(st.app.inspector, InspectorTab::People);
        assert_eq!(st.app.people_tab, PeopleTab::Chat);
        assert!(
            !st.app.notices.iter().any(|n| n.id == notice_id),
            "following a notice link must dismiss the notice"
        );
    }
}
