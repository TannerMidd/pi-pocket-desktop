//! Session selection, subagents, workspace boards, Find, and inspector.

use pp_protocol::types::{ClientEntry, ConversationId};
use pp_state::{AppAction, InspectorTab};
use rune_kit::diff::{DiffMode, DiffState, parse as parse_unified_diff};

use crate::worker::BackendCommand;

use super::{DesktopState, WorkspaceBoard, has_extension_named};

mod failures;
mod find;

pub use failures::DismissedSeen;
pub(crate) use find::FIND_FULL_READS_LIMIT;
pub use find::FindState;

impl DesktopState {
    /// Alias for [`Self::select_session`].
    pub fn switch_to_session(&mut self, id: ConversationId) {
        self.select_session(id);
    }

    /// Sends a deduplicated `MarkSeen` update to the server for `conv_id`.
    pub fn maybe_mark_seen(&mut self, conv_id: ConversationId) {
        self.app.mark_session_seen(conv_id);
        let session_ts = self
            .app
            .session_by_id(conv_id)
            .map(|s| {
                s.updated_at
                    .max(s.ended_at.unwrap_or(0))
                    .max(s.chat_at.unwrap_or(0))
            })
            .unwrap_or(0);
        let (entry_ts, latest_id) = self
            .app
            .rooms
            .get(&conv_id)
            .map(|r| {
                let last_id = r.order.last().copied().unwrap_or(0);
                let ts = r
                    .entries
                    .get(&last_id)
                    .and_then(|e| match e {
                        ClientEntry::User { at, .. }
                        | ClientEntry::Assistant { at, .. }
                        | ClientEntry::ToolResult { at, .. } => *at,
                        _ => None,
                    })
                    .unwrap_or(0);
                (ts, last_id)
            })
            .unwrap_or((0, 0));
        let watermark = session_ts.max(entry_ts).max(latest_id);
        if watermark == 0 {
            return;
        }
        let prev = self.last_seen_sent.get(&conv_id).copied().unwrap_or(0);
        if watermark > prev
            && crate::ui::server_compat::server_feature_available(
                self,
                crate::ui::server_compat::ServerFeature::CrossDeviceSeen,
            )
        {
            self.last_seen_sent.insert(conv_id, watermark);
            self.send_command(BackendCommand::MarkSeen {
                items: vec![(conv_id, watermark)],
            });
        }
    }

    /// Snapshot of a session's list summary for Appearance's "Wait for updates" (P-055).
    pub(crate) fn session_seen_snapshot(
        &self,
        id: ConversationId,
    ) -> Option<super::RoomSeenSnapshot> {
        let s = self.app.sessions.iter().find(|each| each.id == id)?;
        Some(super::RoomSeenSnapshot {
            updated_at: s.updated_at,
            ended_at: s.ended_at,
            busy: s.busy,
        })
    }

    /// Records the session summary last observed while `id` was shown.
    pub(crate) fn record_session_seen_snapshot(&mut self, id: ConversationId) {
        if let Some(snap) = self.session_seen_snapshot(id) {
            self.session_hold.seen_snapshots.insert(id, snap);
        }
    }

    /// The one place that changes the session on screen: it swaps the drafts, sends the one
    /// `SwitchSession` (the worker numbers it), and loads the panels of the new session.
    pub fn select_session(&mut self, id: ConversationId) {
        let prev_session = self.app.active_session;
        if self.workspace_board.is_some() {
            self.close_workspace_board();
        }
        // ST-17, as web `navigate`: the session is already shown on an open connection.
        if prev_session == Some(id) && self.app.connection_id.is_some() {
            return;
        }
        if let Some(prev_id) = prev_session {
            self.record_session_seen_snapshot(prev_id);
        }
        self.session_hold.holding = None;
        if self.app.wait_for_updates
            && self.app.connection_id.is_some()
            && !self.app.demo_mode
            && self.app.rooms.contains_key(&id)
            && let Some(prev) = self.session_hold.seen_snapshots.get(&id).copied()
        {
            let changed = match self.session_seen_snapshot(id) {
                None => true,
                Some(cur) => {
                    cur.busy
                        || prev.busy
                        || cur.updated_at != prev.updated_at
                        || cur.ended_at != prev.ended_at
                }
            };
            if changed {
                self.session_hold.holding = Some(id);
            }
        }
        self.transcript_limit = 36;
        self.dispatch(AppAction::SwitchSession(Some(id)));
        self.maybe_mark_seen(id);
        // Automatically fetch metadata for the newly selected room when connected
        if self.cmd_tx.is_some() && !self.app.demo_mode {
            self.send_command(BackendCommand::App(AppAction::LoadChanges(id)));
            self.send_command(BackendCommand::App(AppAction::LoadFiles(id)));
            self.send_command(BackendCommand::App(AppAction::LoadPrompts(id)));
            self.maybe_load_room_extensions(id, true);
            if self.app.inspector == InspectorTab::Browser && prev_session != Some(id) {
                self.send_command(BackendCommand::App(AppAction::LoadBrowser(id)));
                self.send_command(BackendCommand::StartBrowserFrames { conv_id: id });
            }
            if self.app.inspector == InspectorTab::Design && prev_session != Some(id) {
                self.design.selected_artifact = None;
                self.design.selected_version = None;
                self.design.preview_key = None;
                self.design.preview_loading = false;
                self.design.preview_error = None;
                self.design.artifacts_loading = true;
                self.design.system_loading = true;
                self.send_command(BackendCommand::LoadDesignArtifacts { conv_id: id });
                if crate::ui::server_compat::server_feature_available(
                    self,
                    crate::ui::server_compat::ServerFeature::DesignSystem,
                ) {
                    self.send_command(BackendCommand::LoadDesignSystem { conv_id: id });
                }
            }
            self.prefetch_visible_entry_images(id);
        }
    }

    /// Returns `true` when `conv_id` is an ordinary session eligible for session-only
    /// extension routes (`ask-someone`, `antigravity`).
    ///
    /// Subagents, PiP boards, and bare conversations are excluded from the server's
    /// session catalogue and return HTTP 404 on those routes.
    pub fn is_ordinary_session(&self, conv_id: ConversationId) -> bool {
        if let Some(room) = self.app.rooms.get(&conv_id)
            && (room.header.kind == "subagent"
                || room.header.kind == "conversation"
                || room.header.parent.is_some()
                || room.header.pip == Some(true))
        {
            return false;
        }
        if self
            .app
            .subagents_board
            .iter()
            .any(|e| e.conversation_id == conv_id || e.id == conv_id)
        {
            return false;
        }
        if self
            .app
            .rooms
            .values()
            .any(|r| r.subagents.iter().any(|sub| sub.conversation_id == conv_id))
        {
            return false;
        }
        if !self.app.sessions.is_empty() {
            return self.app.sessions.iter().any(|s| s.id == conv_id);
        }
        true
    }

    /// Loads Antigravity runs and Ask-Someone questions for `conv_id` when those extensions are active.
    pub fn maybe_load_room_extensions(&mut self, conv_id: ConversationId, force: bool) {
        if self.cmd_tx.is_none() || self.app.demo_mode {
            return;
        }
        if !self.is_ordinary_session(conv_id) {
            return;
        }
        let has_agy = has_extension_named(&self.app.server_meta.extensions, "antigravity")
            && crate::ui::server_compat::server_feature_available(
                self,
                crate::ui::server_compat::ServerFeature::Antigravity,
            );
        let has_ask_someone = has_extension_named(&self.app.server_meta.extensions, "ask-someone");
        if has_agy && (force || !self.agy_runs_requested.contains(&conv_id)) {
            self.agy_runs_requested.insert(conv_id);
            self.send_command(BackendCommand::LoadAgyRuns { conv_id });
        }
        if has_ask_someone && (force || !self.ask_someone_requested.contains(&conv_id)) {
            self.ask_someone_requested.insert(conv_id);
            self.send_command(BackendCommand::LoadAskSomeone { conv_id });
        }
    }

    /// Opens a child subagent session, auto-unhiding it if hidden and dismissing unresolved failures.
    pub fn open_subagent(&mut self, subagent_conv_id: ConversationId) {
        let mut is_hidden = false;
        let mut dismiss_at: Option<u64> = None;

        if let Some(entry) = self
            .app
            .subagents_board
            .iter()
            .find(|e| e.conversation_id == subagent_conv_id || e.id == subagent_conv_id)
        {
            if entry.hidden {
                is_hidden = true;
            }
            if entry.is_unresolved_failure() {
                dismiss_at = Some(entry.answered_at.or(entry.asked_at).unwrap_or(0));
            }
        } else if let Some(room) = self.app.active_room()
            && let Some(sub) = room
                .subagents
                .iter()
                .find(|s| s.conversation_id == subagent_conv_id)
        {
            if sub.hidden {
                is_hidden = true;
            }
            if sub.failed && !sub.dealt {
                dismiss_at = Some(sub.answered_at.or(sub.asked_at).unwrap_or(0));
            }
        }

        if is_hidden
            && crate::ui::server_compat::server_feature_available(
                self,
                crate::ui::server_compat::ServerFeature::HiddenSessions,
            )
        {
            self.send_command(BackendCommand::SetSubagentHidden {
                conv_id: subagent_conv_id,
                hidden: false,
                at: None,
            });
        }
        if let Some(at) = dismiss_at {
            self.send_command(BackendCommand::DismissSubagent {
                conv_id: subagent_conv_id,
                at,
            });
        }
        self.select_session(subagent_conv_id);
    }

    /// Opens a full-pane workspace board (`Subagents`, `Running`, or `Family`) and kicks off live loaders.
    pub fn open_workspace_board(&mut self, board: WorkspaceBoard) {
        let was_subagents = matches!(self.workspace_board, Some(WorkspaceBoard::Subagents));
        let now_subagents = matches!(board, WorkspaceBoard::Subagents);
        if was_subagents && !now_subagents && self.app.inspector != InspectorTab::Subagents {
            self.send_command(BackendCommand::SubscribeSubagents { on: false });
        }
        let was_family = matches!(self.workspace_board, Some(WorkspaceBoard::Family { .. }));
        let now_family = matches!(board, WorkspaceBoard::Family { .. });
        if was_family
            && !now_family
            && let Some(idx) = self.session_index.as_deref_mut()
        {
            idx.reset();
        }
        match &board {
            WorkspaceBoard::Subagents => {
                self.workspace_board = Some(board);
                self.send_command(BackendCommand::LoadSubagentsBoard);
                self.send_command(BackendCommand::SubscribeSubagents { on: true });
            }
            WorkspaceBoard::Running => {
                self.workspace_board = Some(board);
                self.send_command(BackendCommand::LoadRunningBoard);
            }
            WorkspaceBoard::Family { .. } => {
                self.workspace_board = Some(board);
            }
        }
    }

    /// Closes any open workspace board and unsubscribes live subagent updates if needed.
    pub fn close_workspace_board(&mut self) {
        if matches!(self.workspace_board, Some(WorkspaceBoard::Subagents))
            && self.app.inspector != InspectorTab::Subagents
        {
            self.send_command(BackendCommand::SubscribeSubagents { on: false });
        }
        if matches!(self.workspace_board, Some(WorkspaceBoard::Family { .. }))
            && let Some(idx) = self.session_index.as_deref_mut()
        {
            idx.reset();
        }
        self.workspace_board = None;
    }

    pub fn open_inspector(&mut self, tab: InspectorTab) {
        if tab == InspectorTab::Peeks && !self.supports_peeks() {
            return;
        }
        let was = self.app.inspector;
        self.app.toggle_inspector(tab);
        let now = self.app.inspector;
        self.leave_inspector_tab(was, now);
        let panel_now = matches!(
            now,
            InspectorTab::Files
                | InspectorTab::Changes
                | InspectorTab::Browser
                | InspectorTab::People
                | InspectorTab::Design
        );
        let panel_was = matches!(
            was,
            InspectorTab::Files
                | InspectorTab::Changes
                | InspectorTab::Browser
                | InspectorTab::People
                | InspectorTab::Design
        );
        if let Some(active) = self.app.active_session
            && (panel_now || (now == InspectorTab::None && panel_was))
        {
            self.remember_inspector(active, now);
        }
        self.save_prefs();

        if now == InspectorTab::None {
            return;
        }
        match now {
            InspectorTab::Subagents => {
                self.send_command(BackendCommand::LoadSubagentsBoard);
                self.send_command(BackendCommand::SubscribeSubagents { on: true });
            }
            InspectorTab::Running => {
                self.send_command(BackendCommand::LoadRunningBoard);
            }
            InspectorTab::Pip => {
                self.dispatch(AppAction::TogglePip(true));
            }
            InspectorTab::Browser => {
                if let Some(id) = self.app.active_session {
                    self.dispatch(AppAction::LoadBrowser(id));
                    self.send_command(BackendCommand::StartBrowserFrames { conv_id: id });
                }
            }
            InspectorTab::Files => {
                if let Some(id) = self.app.active_session {
                    self.dispatch(AppAction::LoadFiles(id));
                }
            }
            InspectorTab::Changes => {
                if let Some(id) = self.app.active_session {
                    self.dispatch(AppAction::LoadChanges(id));
                    self.sync_diff_state();
                }
            }
            InspectorTab::People => self.sync_notes_editor(),
            InspectorTab::Peeks => {
                let ids = self.peek_candidate_ids();
                self.dispatch(AppAction::SubscribePeeks(ids));
            }
            InspectorTab::Design => {
                self.open_design_studio(self.design.selected_artifact.clone());
            }
            InspectorTab::None => {}
        }
    }

    /// Ends what the inspector tab `was` keeps live when the inspector shows `now` instead:
    /// browser frames, the subagents subscription (unless the board still shows), PiP, and peeks.
    /// Every way that changes the tab uses it (X-106).
    pub(crate) fn leave_inspector_tab(&mut self, was: InspectorTab, now: InspectorTab) {
        if was == now {
            return;
        }
        match was {
            InspectorTab::Browser => self.send_command(BackendCommand::StopBrowserFrames),
            // The board and the tab share one server subscription: it ends when neither shows.
            InspectorTab::Subagents
                if !matches!(self.workspace_board, Some(WorkspaceBoard::Subagents)) =>
            {
                self.send_command(BackendCommand::SubscribeSubagents { on: false });
            }
            InspectorTab::Pip => self.dispatch(AppAction::TogglePip(false)),
            // An empty list ends the peeks of this connection (TR-14, `web/peeks.js`).
            InspectorTab::Peeks => self.dispatch(AppAction::SubscribePeeks(Vec::new())),
            _ => {}
        }
    }

    /// The sessions that the Peeks tab shows: up to 12 sessions that are not archived, other
    /// than the open one.
    fn peek_candidate_ids(&self) -> Vec<ConversationId> {
        crate::ui::inspector::peek_candidate_ids(self)
    }

    /// Subscribes the new connection again for the panels that are open (TR-04).
    ///
    /// The server keeps the PiP view, the live subagents board, and the peeks per connection,
    /// and a new connection (a reconnect, a server restart) starts with none. The web app sends
    /// them again when its `streamId` changes (`web/pip.js`, `web/subagents-board.js`,
    /// `web/peeks.js`).
    pub(super) fn resubscribe_open_panels(&mut self) {
        if self.app.inspector == InspectorTab::Pip {
            self.dispatch(AppAction::TogglePip(true));
        }
        if self.app.inspector == InspectorTab::Subagents
            || matches!(self.workspace_board, Some(WorkspaceBoard::Subagents))
        {
            self.send_command(BackendCommand::SubscribeSubagents { on: true });
        }
        if self.app.inspector == InspectorTab::Peeks {
            let ids = self.peek_candidate_ids();
            if !ids.is_empty() {
                self.dispatch(AppAction::SubscribePeeks(ids));
            }
        }
    }

    pub fn sync_notes_editor(&mut self) {
        if let Some(text) = self
            .app
            .active_room()
            .and_then(|r| r.notes.as_ref())
            .map(|n| n.text.clone())
            && self.notes_edit.text != text
        {
            self.notes_edit.replace_text(&text);
        }
    }

    pub fn sync_diff_state(&mut self) {
        let Some(id) = self.app.active_session else {
            return;
        };
        let Some(room) = self.app.rooms.get(&id) else {
            return;
        };
        let path = room.selected_diff_path.clone().unwrap_or_default();
        let patch = room.selected_diff_patch.as_deref().unwrap_or("");
        let key = (id, path, patch.len(), self.app.diff_split);
        if self.diff_cache_key.as_ref() == Some(&key) {
            return;
        }
        let files = parse_unified_diff(patch);
        let mut ds = DiffState::new(files);
        ds.set_mode(if self.app.diff_split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        });
        *self.diff_state = ds;
        self.diff_cache_key = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use pp_state::family::{IndexScope, IndexSort};

    use crate::app_state::{DesktopState, WorkspaceBoard};
    use crate::ui::boards::SessionIndexState;

    #[inline(never)]
    fn check_switch_from_index_resets(target: WorkspaceBoard, label: &str) {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.open_workspace_board(WorkspaceBoard::Family {
            root_id: 101,
            filter: "all".into(),
            page: 0,
        });
        {
            let idx = st
                .session_index
                .get_or_insert_with(SessionIndexState::new_boxed);
            idx.set_scope(IndexScope::Attention, 101);
            idx.sort = Some(IndexSort::Priority);
            idx.search.replace_text("stale-query");
        }

        st.open_workspace_board(target.clone());

        assert_eq!(
            st.workspace_board,
            Some(target),
            "X-287 ({label}): open_workspace_board must switch to the target board"
        );
        let idx = st
            .session_index
            .as_deref()
            .expect("X-287: session_index box exists");
        assert_eq!(
            idx.scope, None,
            "X-287 ({label}): switching away from Session Index must reset scope"
        );
        assert_eq!(
            idx.origin_root_id, None,
            "X-287 ({label}): switching away from Session Index must reset origin_root_id"
        );
        assert_eq!(
            idx.sort, None,
            "X-287 ({label}): switching away from Session Index must reset sort"
        );
        assert!(
            idx.open_menu.is_none(),
            "X-287 ({label}): switching away from Session Index must reset open_menu"
        );
        assert!(
            idx.menu_fallback_for.is_none(),
            "X-287 ({label}): switching away from Session Index must reset menu_fallback_for"
        );
        assert!(
            idx.search.text.is_empty(),
            "X-287 ({label}): switching away from Session Index must clear search text, got {:?}",
            idx.search.text
        );
    }

    #[inline(never)]
    fn check_family_to_family_keeps_prepared_index() {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.open_workspace_board(WorkspaceBoard::Family {
            root_id: 0,
            filter: "all".into(),
            page: 0,
        });
        {
            let idx = st
                .session_index
                .get_or_insert_with(SessionIndexState::new_boxed);
            idx.reset();
            idx.set_scope(IndexScope::Work, 0);
            idx.search.replace_text("active-filter");
        }

        // Re-opening Family (as `open_session_index` does after priming `session_index`) must not
        // wipe the state prepared for the Family visit.
        st.open_workspace_board(WorkspaceBoard::Family {
            root_id: 0,
            filter: "all".into(),
            page: 0,
        });

        let idx = st
            .session_index
            .as_deref()
            .expect("X-287: session_index box exists");
        assert_eq!(
            idx.scope,
            Some(IndexScope::Work),
            "X-287: re-opening Family must keep the newly chosen scope"
        );
        assert_eq!(
            idx.search.text, "active-filter",
            "X-287: re-opening Family must keep the newly chosen search query"
        );
    }

    #[test]
    fn t129_x287_index_resets_on_board_switch() {
        check_switch_from_index_resets(WorkspaceBoard::Running, "Family -> Running");
        check_switch_from_index_resets(WorkspaceBoard::Subagents, "Family -> Subagents");
        check_family_to_family_keeps_prepared_index();
    }
}


#[cfg(test)]
mod p044_tests {
    use pp_protocol::types::SessionListItem;
    use pp_state::InspectorTab;

    use crate::app_state::DesktopState;

    fn with_sessions() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.sessions = vec![
            SessionListItem {
                id: 7,
                title: Some("Seven".into()),
                ..SessionListItem::default()
            },
            SessionListItem {
                id: 8,
                title: Some("Eight".into()),
                ..SessionListItem::default()
            },
        ];
        st
    }

    #[test]
    fn p044_each_session_keeps_its_inspector_tab() {
        let mut st = with_sessions();
        st.app.active_session = Some(7);
        st.open_inspector(InspectorTab::Files);
        assert_eq!(st.app.inspector, InspectorTab::Files);

        st.select_session(8);
        assert_eq!(
            st.app.inspector,
            InspectorTab::None,
            "a session never seen shows no panel"
        );
        st.open_inspector(InspectorTab::Changes);
        assert_eq!(st.app.inspector, InspectorTab::Changes);

        st.select_session(7);
        assert_eq!(st.app.inspector, InspectorTab::Files);
        st.select_session(8);
        assert_eq!(st.app.inspector, InspectorTab::Changes);

        let prefs = st.to_local_prefs();
        let mut restarted = with_sessions();
        restarted.hydrate_from_prefs(prefs);
        restarted.select_session(8);
        assert_eq!(
            restarted.app.inspector,
            InspectorTab::Changes,
            "the panel comes back after a restart"
        );
        restarted.select_session(7);
        assert_eq!(restarted.app.inspector, InspectorTab::Files);
    }
}
