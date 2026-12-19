//! In-transcript Find: whole-session paging (active context + pre-compaction history),
//! one-shot full-text loading for cut entries, stop/resume, and Pinned sub-view state.

use std::collections::HashSet;

use pp_protocol::types::{ClientBlock, ClientEntry, ConversationId};
use pp_state::RoomState;
use serde_json::Value;

use crate::worker::BackendCommand;

use super::super::{DesktopState, Overlay};

/// Rows requested per active-context page during Find.
pub(crate) const FIND_CONTEXT_ROWS: u32 = 200;

/// Maximum number of pre-compaction history pages Find fetches (matches web `FIND_PAGES`).
pub(crate) const FIND_HISTORY_MAX_PAGES: usize = 25;

/// Maximum number of cut/clipped entries Find fetches in full per session (matches web `FULL_READS`).
pub(crate) const FIND_FULL_READS_LIMIT: usize = 50;

/// Active page request currently in flight for Find.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindInFlight {
    Context {
        conv_id: ConversationId,
        before: u64,
    },
    History {
        conv_id: ConversationId,
        before: Option<u64>,
    },
}

/// Whole-session Find state (P-029, P-030).
#[derive(Debug, Clone, Default)]
pub struct FindState {
    /// Conversation the current Find search targets.
    pub active_conv: Option<ConversationId>,
    /// True when the search started while `Overlay::Find` was open (closing the overlay stops it).
    pub overlay_bound: bool,
    /// True after the person clicked Stop; halts automatic paging until resumed or reopened.
    pub stopped: bool,
    /// In-flight page request (at most one active-context or pre-compaction history page at a time).
    pub in_flight: Option<FindInFlight>,
    /// Active-context paging reached the start of `room.order` or made no progress.
    pub context_exhausted: bool,
    /// Pre-compaction history paging reached the start, hit `FIND_HISTORY_MAX_PAGES`, or stalled.
    pub history_exhausted: bool,
    /// True when history paging stopped because it hit `FIND_HISTORY_MAX_PAGES`.
    pub history_capped: bool,
    /// Pre-compaction history pages loaded during the current search.
    pub history_pages: usize,
    /// Cut entries already requested via `LoadFullEntry`, keyed by `(conv_id, entry_id)`.
    pub requested_full_entries: HashSet<(ConversationId, u64)>,
    /// Cut entries whose `LoadFullEntry` is still awaiting `FullEntryLoaded`.
    pub pending_full_entries: HashSet<(ConversationId, u64)>,
    /// Total cut entries observed in the active session (for the `FIND_FULL_READS_LIMIT` note).
    pub cut_entries_total: usize,
    /// When true, Find shows the session's pinned messages; Back returns to the query.
    pub pinned_view: bool,
}

impl FindState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn reset_for_conv(&mut self, conv_id: ConversationId) {
        self.active_conv = Some(conv_id);
        self.overlay_bound = false;
        self.stopped = false;
        self.in_flight = None;
        self.context_exhausted = false;
        self.history_exhausted = false;
        self.history_capped = false;
        self.history_pages = 0;
        self.pending_full_entries.clear();
        self.cut_entries_total = 0;
        self.pinned_view = false;
    }

    pub fn clear_paging_flags(&mut self) {
        self.stopped = false;
        self.in_flight = None;
        self.context_exhausted = false;
        self.history_exhausted = false;
        self.history_capped = false;
        self.history_pages = 0;
        self.pending_full_entries.clear();
    }
}

/// Returns true when the server clipped or truncated `entry` and its full text can be loaded
/// via `GET /api/c/:id/entry/:entryId`.
pub(crate) fn find_entry_is_cut(entry: &ClientEntry) -> bool {
    match entry {
        ClientEntry::User {
            presentation: Some(pres),
            ..
        } => pres.clipped.is_some(),
        ClientEntry::Shell { truncated, .. } | ClientEntry::Command { truncated, .. } => {
            *truncated == Some(true)
        }
        ClientEntry::ToolResult {
            clipped, partial, ..
        } => {
            *partial == Some(true)
                || clipped
                    .as_ref()
                    .is_some_and(|v| !v.is_null() && *v != Value::Bool(false))
        }
        ClientEntry::Assistant {
            blocks, partial, ..
        } => {
            *partial == Some(true)
                || blocks.iter().any(|b| match b {
                    ClientBlock::ToolCall {
                        clipped, partial, ..
                    } => {
                        *partial == Some(true)
                            || clipped.as_ref().is_some_and(|m| !m.is_empty())
                    }
                    ClientBlock::Thinking { partial, .. } => *partial == Some(true),
                    _ => false,
                })
        }
        _ => false,
    }
}

/// Returns true when `room` has pre-compaction / pre-reset history pages left to load.
fn room_has_more_history(room: &RoomState, history_exhausted: bool) -> bool {
    if history_exhausted {
        return false;
    }
    if room.history_has_more {
        return true;
    }
    if room.history_entries.is_empty() {
        return room
            .order
            .first()
            .and_then(|id| room.entries.get(id))
            .is_some_and(|entry| {
                matches!(
                    entry,
                    ClientEntry::Compaction { .. } | ClientEntry::Reset { .. }
                )
            });
    }
    false
}

/// Anchor `before` id for the next pre-compaction history page.
fn room_next_history_before(room: &RoomState) -> Option<u64> {
    if room.history_entries.is_empty() {
        room.history_next_before
            .or_else(|| room.order.first().copied())
    } else {
        room.history_next_before
            .or_else(|| room.history_entries.iter().map(ClientEntry::id).min())
    }
}

/// Collects ids of cut entries in `room`, newest first, deduplicated.
fn collect_cut_entry_ids(room: &RoomState) -> Vec<u64> {
    let mut seen: HashSet<u64> = HashSet::new();
    let mut out: Vec<u64> = Vec::new();

    for &eid in room.order.iter().rev() {
        if seen.insert(eid)
            && let Some(entry) = room.entries.get(&eid)
            && find_entry_is_cut(entry)
        {
            out.push(eid);
        }
    }

    let mut extra: Vec<&ClientEntry> = room
        .entries
        .values()
        .filter(|e| !seen.contains(&e.id()))
        .collect();
    extra.sort_by_key(|e| std::cmp::Reverse(e.id()));
    for entry in extra {
        if seen.insert(entry.id()) && find_entry_is_cut(entry) {
            out.push(entry.id());
        }
    }

    let mut hist: Vec<&ClientEntry> = room.history_entries.iter().collect();
    hist.sort_by_key(|e| std::cmp::Reverse(e.id()));
    for entry in hist {
        if seen.insert(entry.id()) && find_entry_is_cut(entry) {
            out.push(entry.id());
        }
    }

    out
}

impl DesktopState {
    /// Opens in-transcript Find and begins loading earlier pages and cut entries across the session.
    pub fn open_find(&mut self, initial_query: &str) {
        let Some(id) = self.app.active_session else {
            return;
        };
        if self.find.active_conv != Some(id) {
            self.find.reset_for_conv(id);
            self.surface_text_edits.remove("__overlay__:find");
            if initial_query.is_empty() {
                self.find_query.clear();
            }
        } else {
            self.find.clear_paging_flags();
            self.find.pinned_view = false;
        }
        self.find.overlay_bound = true;
        if !initial_query.is_empty() {
            self.find_query = initial_query.to_string();
            self.surface_text_edits.remove("__overlay__:find");
        }
        self.find_selected_idx = 0;
        self.open_overlay(Overlay::Find);
        self.advance_find_search(id);
    }

    /// Updates the Find query and starts/continues whole-session paging and cut-entry fetching.
    pub fn set_find_query(&mut self, query: impl Into<String>) {
        self.find_query = query.into();
        self.find_selected_idx = 0;
        let Some(id) = self.app.active_session else {
            return;
        };
        if self.find.active_conv != Some(id) {
            self.find.reset_for_conv(id);
            self.find.overlay_bound = self.overlay == Some(Overlay::Find);
        }
        if !self.find_query.trim().is_empty() && !self.find.stopped {
            self.advance_find_search(id);
        }
    }

    /// Stops automatic whole-session paging for the current Find search.
    pub fn stop_find_search(&mut self) {
        self.find.stopped = true;
        self.find.in_flight = None;
        self.find.pending_full_entries.clear();
        self.find_loading_history = false;
    }

    /// Resumes whole-session paging after the person clicked Stop.
    pub fn resume_find_search(&mut self) {
        let Some(id) = self.app.active_session else {
            return;
        };
        if self.find.active_conv != Some(id) {
            self.find.reset_for_conv(id);
            self.find.overlay_bound = self.overlay == Some(Overlay::Find);
        } else {
            self.find.clear_paging_flags();
        }
        self.advance_find_search(id);
    }

    /// Returns true while Find is loading earlier pages or full entries.
    pub fn find_is_searching(&self) -> bool {
        self.find_loading_history
            || self.find.in_flight.is_some()
            || !self.find.pending_full_entries.is_empty()
    }

    /// Returns true when `conv_id` still has unloaded active-context or pre-compaction pages.
    pub fn find_has_unloaded_pages(&self, conv_id: ConversationId) -> bool {
        let Some(room) = self.app.rooms.get(&conv_id) else {
            return false;
        };
        (!self.find.context_exhausted && pp_state::earlier_anchor(room).is_some())
            || room_has_more_history(room, self.find.history_exhausted)
    }

    /// Requests full text (once each, up to `FIND_FULL_READS_LIMIT`) for any known cut entries.
    fn request_find_full_entries(&mut self, conv_id: ConversationId) {
        if self.app.demo_mode {
            return;
        }
        let Some(room) = self.app.rooms.get(&conv_id) else {
            return;
        };
        let cut_ids = collect_cut_entry_ids(room);
        self.find.cut_entries_total = cut_ids.len();

        let to_fetch: Vec<u64> = cut_ids
            .into_iter()
            .take(FIND_FULL_READS_LIMIT)
            .filter(|eid| self.find.requested_full_entries.insert((conv_id, *eid)))
            .collect();

        for entry_id in to_fetch {
            self.find.pending_full_entries.insert((conv_id, entry_id));
            self.send_command(BackendCommand::LoadFullEntry {
                id: conv_id,
                entry_id,
            });
        }
    }

    /// Advances whole-session Find loading: cut entries, then active-context pages, then
    /// pre-compaction history pages until the start of the session.
    pub(crate) fn advance_find_search(&mut self, conv_id: ConversationId) {
        if self.app.demo_mode || self.find.stopped {
            self.find_loading_history = false;
            return;
        }
        if self.find.overlay_bound && self.overlay != Some(Overlay::Find) {
            self.find.in_flight = None;
            self.find.pending_full_entries.clear();
            self.find_loading_history = false;
            return;
        }

        self.request_find_full_entries(conv_id);

        if self.find.in_flight.is_some() {
            self.find_loading_history = true;
            return;
        }

        let Some(room) = self.app.rooms.get(&conv_id) else {
            self.find_loading_history = !self.find.pending_full_entries.is_empty();
            return;
        };

        // 1. Load earlier pages of the active context until `earlier_anchor` is None.
        if !self.find.context_exhausted
            && let Some(before) = pp_state::earlier_anchor(room)
        {
            self.find.in_flight = Some(FindInFlight::Context { conv_id, before });
            self.find_loading_history = true;
            self.send_command(BackendCommand::LoadEarlierContext {
                id: conv_id,
                before,
                rows: Some(FIND_CONTEXT_ROWS),
            });
            return;
        }
        self.find.context_exhausted = true;

        // 2. Load pre-compaction / pre-reset history pages until the start or `FIND_HISTORY_MAX_PAGES`.
        if self.find.history_pages >= FIND_HISTORY_MAX_PAGES {
            if room.history_has_more {
                self.find.history_capped = true;
            }
            self.find.history_exhausted = true;
            self.find_loading_history = !self.find.pending_full_entries.is_empty();
            return;
        }

        if room_has_more_history(room, self.find.history_exhausted) {
            let before = room_next_history_before(room);
            self.find.in_flight = Some(FindInFlight::History { conv_id, before });
            self.find_loading_history = true;
            self.send_command(BackendCommand::LoadEarlierHistory {
                id: conv_id,
                before,
                around: None,
                until: None,
            });
            return;
        }

        self.find.history_exhausted = true;
        self.find_loading_history = !self.find.pending_full_entries.is_empty();
    }

    /// Continues Find paging after `BackendEvent::ContextPageLoaded` is applied.
    pub(crate) fn on_find_context_page_loaded(
        &mut self,
        conv_id: ConversationId,
        before: u64,
        prev_anchor: Option<u64>,
        applied: bool,
        page_empty: bool,
    ) {
        let matches_inflight = matches!(
            self.find.in_flight,
            Some(FindInFlight::Context {
                conv_id: cid,
                before: b,
            }) if cid == conv_id && b == before
        );
        if !matches_inflight {
            if !applied {
                self.find_loading_history = false;
            }
            return;
        }
        self.find.in_flight = None;

        let next_anchor = self
            .app
            .rooms
            .get(&conv_id)
            .and_then(pp_state::earlier_anchor);
        if !applied || page_empty || next_anchor.is_none() || next_anchor == prev_anchor {
            self.find.context_exhausted = true;
        }

        if self.find.active_conv == Some(conv_id) && !self.find.stopped {
            self.advance_find_search(conv_id);
        } else {
            self.find_loading_history = false;
        }
    }

    /// Ends Find's active-context wait after `BackendEvent::ContextPageFailed`.
    pub(crate) fn on_find_context_page_failed(&mut self, conv_id: ConversationId) {
        if matches!(
            self.find.in_flight,
            Some(FindInFlight::Context { conv_id: cid, .. }) if cid == conv_id
        ) {
            self.find.in_flight = None;
            self.find.context_exhausted = true;
        }
        self.find_loading_history = false;
    }

    /// Continues Find paging after `ServerEvent::HistoryLoaded` is applied.
    pub(crate) fn on_find_history_loaded(
        &mut self,
        conv_id: ConversationId,
        page_entries_len: usize,
    ) {
        let requested_before = match self.find.in_flight {
            Some(FindInFlight::History {
                conv_id: cid,
                before,
            }) if cid == conv_id => before,
            _ => return,
        };
        self.find.in_flight = None;
        self.find.history_pages = self.find.history_pages.saturating_add(1);

        let Some(room) = self.app.rooms.get(&conv_id) else {
            self.find.history_exhausted = true;
            self.find_loading_history = false;
            return;
        };

        let next_before = room_next_history_before(room);
        let made_progress = page_entries_len > 0 && next_before != requested_before;
        if !room.history_has_more || !made_progress {
            self.find.history_exhausted = true;
        } else if self.find.history_pages >= FIND_HISTORY_MAX_PAGES {
            self.find.history_capped = true;
            self.find.history_exhausted = true;
        }

        if self.find.active_conv == Some(conv_id) && !self.find.stopped {
            self.advance_find_search(conv_id);
        } else {
            self.find_loading_history = false;
        }
    }

    /// Ends Find's pre-compaction history wait after `BackendEvent::HistoryPageFailed`.
    pub(crate) fn on_find_history_page_failed(&mut self, conv_id: ConversationId) {
        if matches!(
            self.find.in_flight,
            Some(FindInFlight::History { conv_id: cid, .. }) if cid == conv_id
        ) {
            self.find.in_flight = None;
            self.find.history_exhausted = true;
        }
        if self.find.active_conv == Some(conv_id) {
            self.find_loading_history =
                self.find.in_flight.is_some() || !self.find.pending_full_entries.is_empty();
        }
    }

    /// Clears pending full-entry state and syncs history slots when `FullEntryLoaded` arrives.
    pub(crate) fn on_find_full_entry_loaded(&mut self, conv_id: ConversationId, entry_id: u64) {
        self.find.pending_full_entries.remove(&(conv_id, entry_id));
        if let Some(room) = self.app.rooms.get_mut(&conv_id)
            && !room.order.contains(&entry_id)
            && let Some(slot) = room.history_entries.iter_mut().find(|e| e.id() == entry_id)
            && let Some(full) = room.entries.remove(&entry_id)
        {
            *slot = full;
        }
        if self.find.active_conv == Some(conv_id) {
            self.find_loading_history =
                self.find.in_flight.is_some() || !self.find.pending_full_entries.is_empty();
        }
    }

    /// Clears pending full-entry state after `BackendEvent::FullEntryFailed`.
    pub(crate) fn on_find_full_entry_failed(&mut self, conv_id: ConversationId, entry_id: u64) {
        self.find.pending_full_entries.remove(&(conv_id, entry_id));
        if self.find.active_conv == Some(conv_id) {
            self.find_loading_history =
                self.find.in_flight.is_some() || !self.find.pending_full_entries.is_empty();
        }
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ClientEntry, ConversationHeader};
    use pp_state::RoomState;

    use crate::app_state::DesktopState;
    use crate::worker::{BackendCommand, BackendEvent};

    #[test]
    fn t59_x140_history_and_full_entry_failures_end_find_search() {
        let mut st = DesktopState::new_with_demo(None, None, false);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        st.cmd_tx = Some(tx);

        let conv_id = 42;
        let mut room = RoomState {
            header: ConversationHeader {
                id: conv_id,
                ..Default::default()
            },
            order: vec![10, 20],
            ..Default::default()
        };
        room.entries.insert(
            10,
            ClientEntry::Compaction {
                id: 10,
                summary: "earlier summary".into(),
            },
        );
        room.entries.insert(
            20,
            ClientEntry::Shell {
                id: 20,
                command: "cat big.log".into(),
                output: "partial".into(),
                status: "done".into(),
                code: Some(0),
                by: None,
                name: None,
                context: None,
                task_id: None,
                truncated: Some(true),
            },
        );
        st.app.rooms.insert(conv_id, room);
        st.app.active_session = Some(conv_id);

        st.open_find("needle");
        assert!(
            st.find_is_searching(),
            "Find must be searching while history page and full entry are in flight"
        );
        let mut cmds = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadEarlierHistory { id: 42, .. }
            )),
            "expected LoadEarlierHistory command, got {cmds:?}"
        );
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadFullEntry {
                    id: 42,
                    entry_id: 20
                }
            )),
            "expected LoadFullEntry command for cut entry 20, got {cmds:?}"
        );

        // Stale failure for another conversation must not stop active Find.
        st.apply_backend_event(BackendEvent::HistoryPageFailed { conv_id: 99 });
        st.apply_backend_event(BackendEvent::FullEntryFailed {
            conv_id: 99,
            entry_id: 20,
        });
        assert!(
            st.find_is_searching(),
            "failure events for another conversation must not cancel active Find"
        );

        // History page error clears in-flight history, but cut entry 20 is still pending.
        st.apply_backend_event(BackendEvent::HistoryPageFailed { conv_id });
        assert!(st.find.in_flight.is_none());
        assert!(st.find.history_exhausted);
        assert!(
            st.find_is_searching(),
            "Find stays searching while cut entry 20 is still pending"
        );

        // Full entry error clears pending cut entry 20 -> Find exits Searching state cleanly.
        st.apply_backend_event(BackendEvent::FullEntryFailed {
            conv_id,
            entry_id: 20,
        });
        assert!(
            !st.find_is_searching(),
            "Find must leave Searching state once both history and full-entry errors settle"
        );
        assert!(!st.find_loading_history);
    }
}
