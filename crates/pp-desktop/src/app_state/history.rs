//! Per-server, per-person, per-conversation prompt history (P-139, L-024).
//!
//! Mirrors `pi-pocket/web/history.js` and `pi-pocket/web/person-storage.js`:
//! - Each `(server_origin, person_id)` keeps a bounded list of up to [`HISTORY_MAX`] (200) records
//!   across sessions, oldest first.
//! - Remembering an entry moves identical text to the newest position only within the same session.
//! - Prompts longer than [`REMEMBER_CHARS`] (20,000) characters are not kept.
//! - When a session has no remembered history yet, recall and Ctrl+R seed from that session's own
//!   user entries (`ClientEntry::User`).

use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ClientEntry, ConversationId, UserInfo};
use pp_state::RoomState;
use rune::{Key, KeyEvent};

use super::DesktopState;

/// Maximum remembered prompts per `(server_origin, person_id)` across sessions
/// (`web/person-storage.js:6`).
pub const HISTORY_MAX: usize = 200;

/// Sent prompts longer than this are not kept for recall (`web/composer.js:248`).
pub const REMEMBER_CHARS: usize = 20_000;

/// Maximum results returned by Ctrl+R prompt history search.
pub const HISTORY_SEARCH_LIMIT: usize = 100;

/// Canonical server origin key for scoping drafts and prompt history.
pub fn server_origin_key(server_url: &str) -> String {
    pp_state::normalize_origin(server_url)
        .unwrap_or_else(|| pp_state::normalize_server_url(server_url))
}

/// Canonical person identifier key for scoping drafts and prompt history.
pub fn person_key(user_id: &str) -> String {
    user_id.trim().to_string()
}

/// Server + person scope key (`(server_origin, person_id)`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PersonScope {
    pub server_origin: String,
    pub person_id: String,
}

impl PersonScope {
    pub fn new(server_url: &str, user_id: &str) -> Self {
        Self {
            server_origin: server_origin_key(server_url),
            person_id: person_key(user_id),
        }
    }

    pub fn session(&self, conversation_id: ConversationId) -> SessionScope {
        SessionScope {
            server_origin: self.server_origin.clone(),
            person_id: self.person_id.clone(),
            conversation_id,
        }
    }
}

/// Full scope key for per-session prompt history and drafts:
/// `(server_origin, person_id, conversation_id)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionScope {
    pub server_origin: String,
    pub person_id: String,
    pub conversation_id: ConversationId,
}

impl SessionScope {
    pub fn new(server_url: &str, user_id: &str, conversation_id: ConversationId) -> Self {
        Self {
            server_origin: server_origin_key(server_url),
            person_id: person_key(user_id),
            conversation_id,
        }
    }

    pub fn person_scope(&self) -> PersonScope {
        PersonScope {
            server_origin: self.server_origin.clone(),
            person_id: self.person_id.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HistoryRecord {
    conversation_id: ConversationId,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HistoryBrowseState {
    scope: SessionScope,
    index: usize,
    recalled_text: String,
    saved_draft: String,
}

/// In-memory scoped prompt history store, bounded per `(server_origin, person_id)` as the web app.
#[derive(Debug, Default)]
pub struct PromptHistoryStore {
    per_person: HashMap<PersonScope, Vec<HistoryRecord>>,
    browsing: Option<HistoryBrowseState>,
    /// Counts the changes, so the prefs saver sees a new prompt (X-154).
    rev: u64,
}

impl PromptHistoryStore {
    /// Changes so far: it grows with each remembered prompt.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Every person's records, oldest first, for the prefs file (X-154).
    pub fn export(&self) -> Vec<(PersonScope, Vec<pp_state::KeptPrompt>)> {
        self.per_person
            .iter()
            .filter(|(_, list)| !list.is_empty())
            .map(|(person, list)| {
                let kept = list
                    .iter()
                    .map(|each| pp_state::KeptPrompt {
                        conversation: each.conversation_id,
                        text: each.text.clone(),
                    })
                    .collect();
                (person.clone(), kept)
            })
            .collect()
    }

    /// Loads `person`'s records from the prefs file, oldest first. Prompts sent since the start
    /// stay newest.
    pub fn import(&mut self, person: PersonScope, records: Vec<pp_state::KeptPrompt>) {
        let list = self.per_person.entry(person).or_default();
        let mut loaded: Vec<HistoryRecord> = records
            .into_iter()
            .filter(|each| {
                let text = each.text.trim();
                !text.is_empty() && text.chars().count() <= REMEMBER_CHARS
            })
            .map(|each| HistoryRecord {
                conversation_id: each.conversation,
                text: each.text.trim().to_string(),
            })
            .filter(|each| !list.contains(each))
            .collect();
        loaded.append(list);
        if loaded.len() > HISTORY_MAX {
            let excess = loaded.len() - HISTORY_MAX;
            loaded.drain(0..excess);
        }
        *list = loaded;
    }

    /// Remembers `text` as the newest prompt in `scope`, deduplicating within that session and
    /// capping the `(server_origin, person_id)` list to [`HISTORY_MAX`].
    pub fn remember(&mut self, scope: &SessionScope, text: &str) {
        let value = text.trim();
        if value.is_empty() || value.chars().count() > REMEMBER_CHARS {
            return;
        }
        self.rev = self.rev.wrapping_add(1);
        let list = self.per_person.entry(scope.person_scope()).or_default();
        list.retain(|each| each.conversation_id != scope.conversation_id || each.text != value);
        list.push(HistoryRecord {
            conversation_id: scope.conversation_id,
            text: value.to_string(),
        });
        if list.len() > HISTORY_MAX {
            let excess = list.len() - HISTORY_MAX;
            list.drain(0..excess);
        }
    }

    /// Remembered prompts for `scope`, oldest first (without room fallback).
    pub fn sent_history(&self, scope: &SessionScope) -> Vec<String> {
        let Some(list) = self.per_person.get(&scope.person_scope()) else {
            return Vec::new();
        };
        list.iter()
            .filter(|each| each.conversation_id == scope.conversation_id)
            .map(|each| each.text.clone())
            .collect()
    }

    /// `true` when `scope` already has at least one remembered entry.
    pub fn has_entries(&self, scope: &SessionScope) -> bool {
        self.per_person.get(&scope.person_scope()).is_some_and(|list| {
            list.iter()
                .any(|each| each.conversation_id == scope.conversation_id)
        })
    }

    /// Seeds `scope` from `room`'s own user entries when `scope` currently has no remembered entries.
    pub fn seed_from_room_if_empty(
        &mut self,
        scope: &SessionScope,
        room: &RoomState,
        user: &UserInfo,
    ) {
        if self.has_entries(scope) {
            return;
        }
        for prompt in extract_room_user_prompts(room, user) {
            self.remember(scope, &prompt);
        }
    }

    /// Prompt history for `scope`, oldest first; when empty, falls back to seeding from `room`'s
    /// user entries (L-024).
    pub fn effective_history(
        &self,
        scope: &SessionScope,
        room: Option<&RoomState>,
        user: &UserInfo,
    ) -> Vec<String> {
        let stored = self.sent_history(scope);
        if !stored.is_empty() {
            return stored;
        }
        match room {
            Some(r) => extract_room_user_prompts(r, user),
            None => Vec::new(),
        }
    }

    /// Searches `scope`'s history (seeding from `room` when empty) for prompts containing every
    /// whitespace-separated word of `query` (case-insensitive), newest first, up to `limit`.
    pub fn search(
        &self,
        scope: &SessionScope,
        room: Option<&RoomState>,
        user: &UserInfo,
        query: &str,
        limit: usize,
    ) -> Vec<String> {
        let words: Vec<String> = query
            .to_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let list = self.effective_history(scope, room, user);
        let mut seen: HashSet<&str> = HashSet::new();
        let mut found: Vec<String> = Vec::new();

        for item in list.iter().rev() {
            if found.len() >= limit {
                break;
            }
            let trimmed = item.trim();
            if trimmed.is_empty() || !seen.insert(trimmed) {
                continue;
            }
            if words.is_empty() {
                found.push(item.clone());
            } else {
                let lower = trimmed.to_lowercase();
                if words.iter().all(|w| lower.contains(w.as_str())) {
                    found.push(item.clone());
                }
            }
        }
        found
    }

    /// Clears active ↑/↓ browsing state.
    pub fn reset_browsing(&mut self) {
        self.browsing = None;
    }
}

/// Extracts a session's own user prompts from `room` in chronological (oldest-first) order,
/// skipping module-presented synthetic entries and other people's messages, deduplicating to
/// keep each prompt at its newest position, and capping at [`HISTORY_MAX`].
pub fn extract_room_user_prompts(room: &RoomState, user: &UserInfo) -> Vec<String> {
    let mut seen_ids: HashSet<u64> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    let have_user = !user.id.is_empty() || !user.name.is_empty();

    let all_entries = room
        .history_entries
        .iter()
        .chain(room.order.iter().filter_map(|id| room.entries.get(id)));

    for entry in all_entries {
        let ClientEntry::User {
            id,
            text,
            from,
            presentation,
            ..
        } = entry
        else {
            continue;
        };
        if !seen_ids.insert(*id) {
            continue;
        }
        if presentation.as_ref().is_some_and(|p| !p.prefixed) {
            continue;
        }
        let author_from_room = room.authors.get(&id.to_string()).map(String::as_str);
        let effective_from = author_from_room
            .or(from.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(author) = effective_from
            && have_user
        {
            let matches_id = !user.id.is_empty() && author == user.id;
            let matches_name = !user.name.is_empty() && author == user.name;
            if !matches_id && !matches_name {
                continue;
            }
        }
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.chars().count() > REMEMBER_CHARS {
            continue;
        }
        if let Some(pos) = out.iter().position(|existing| existing == trimmed) {
            out.remove(pos);
        }
        out.push(trimmed.to_string());
    }

    if out.len() > HISTORY_MAX {
        let excess = out.len() - HISTORY_MAX;
        out.drain(0..excess);
    }
    out
}

impl DesktopState {
    /// Current `(server_origin, person_id)` scope for drafts and prompt history.
    pub fn current_person_scope(&self) -> PersonScope {
        PersonScope::new(&self.app.server_url, &self.app.user.id)
    }

    /// Current `(server_origin, person_id, conversation_id)` scope for `conv_id`.
    pub fn current_session_scope(&self, conv_id: ConversationId) -> SessionScope {
        SessionScope::new(&self.app.server_url, &self.app.user.id, conv_id)
    }

    /// Current scope for the active session, if any.
    pub fn active_session_scope(&self) -> Option<SessionScope> {
        self.app
            .active_session
            .map(|id| self.current_session_scope(id))
    }

    /// Records a sent prompt in `conv_id`'s scoped history, seeding from the session's existing
    /// user entries first when the session's history is empty so earlier turns remain recallable.
    pub fn remember_sent_prompt(&mut self, conv_id: ConversationId, text: &str) {
        let scope = self.current_session_scope(conv_id);
        if let Some(room) = self.app.rooms.get(&conv_id) {
            self.composer_input
                .history_mut()
                .seed_from_room_if_empty(&scope, room, &self.app.user);
        }
        self.composer_input.history_mut().remember(&scope, text);
    }

    /// Effective prompt history for `conv_id` in the current `(server_origin, person_id)` scope,
    /// oldest first (seeded from the room's user entries when empty).
    pub fn session_prompt_history(&self, conv_id: ConversationId) -> Vec<String> {
        let scope = self.current_session_scope(conv_id);
        let room = self.app.rooms.get(&conv_id);
        self.composer_input
            .history()
            .effective_history(&scope, room, &self.app.user)
    }

    /// Searches the active session's prompt history for Ctrl+R (`Overlay::HistorySearch`),
    /// newest first.
    pub fn search_active_prompt_history(&self, query: &str) -> Vec<String> {
        let Some(conv_id) = self.app.active_session else {
            return Vec::new();
        };
        let scope = self.current_session_scope(conv_id);
        let room = self.app.rooms.get(&conv_id);
        self.composer_input.history().search(
            &scope,
            room,
            &self.app.user,
            query,
            HISTORY_SEARCH_LIMIT,
        )
    }

    /// Resets active ↑/↓ prompt history browsing state.
    pub fn reset_history_browsing(&mut self) {
        self.composer_input.history_mut().reset_browsing();
        self.app.history_idx = None;
    }

    /// Handles ↑/↓ prompt history recall in the composer using the active session's scoped
    /// history (seeded from the session's user entries when empty).
    pub fn handle_history_recall_key(&mut self, ev: &KeyEvent) -> bool {
        if ev.mods.primary() || ev.mods.alt || ev.mods.shift {
            return false;
        }
        if !matches!(ev.key, Key::Up | Key::Down) {
            return false;
        }
        let Some(conv_id) = self.app.active_session else {
            return false;
        };
        let scope = self.current_session_scope(conv_id);

        // If the user switched scopes or manually edited the recalled text, exit browsing mode.
        let still_browsing = self
            .composer_input
            .history()
            .browsing
            .as_ref()
            .is_some_and(|b| b.scope == scope && self.composer_edit.text == b.recalled_text);
        if !still_browsing && self.composer_input.history().browsing.is_some() {
            self.reset_history_browsing();
        }

        let list = self.session_prompt_history(conv_id);
        if list.is_empty() {
            return false;
        }

        match ev.key {
            Key::Up => {
                let empty = self.composer_edit.text.trim().is_empty();
                if !empty && !still_browsing {
                    return false;
                }
                if let Some(room) = self.app.rooms.get(&conv_id) {
                    self.composer_input.history_mut().seed_from_room_if_empty(
                        &scope,
                        room,
                        &self.app.user,
                    );
                }
                let (next_idx, saved_draft) = match self.composer_input.history().browsing.as_ref() {
                    Some(b) if still_browsing => (b.index.saturating_sub(1), b.saved_draft.clone()),
                    _ => (list.len() - 1, self.composer_edit.text.clone()),
                };
                let item = list[next_idx].clone();
                self.composer_input.history_mut().browsing = Some(HistoryBrowseState {
                    scope,
                    index: next_idx,
                    recalled_text: item.clone(),
                    saved_draft,
                });
                self.app.history_idx = Some(next_idx);
                self.composer_edit.replace_text(&item);
                self.save_current_draft();
                true
            }
            Key::Down => {
                if !still_browsing {
                    return false;
                }
                let Some(b) = self.composer_input.history().browsing.clone() else {
                    return false;
                };
                if b.index + 1 < list.len() {
                    let next_idx = b.index + 1;
                    let item = list[next_idx].clone();
                    self.composer_input.history_mut().browsing = Some(HistoryBrowseState {
                        scope,
                        index: next_idx,
                        recalled_text: item.clone(),
                        saved_draft: b.saved_draft,
                    });
                    self.app.history_idx = Some(next_idx);
                    self.composer_edit.replace_text(&item);
                } else {
                    self.reset_history_browsing();
                    self.composer_edit.replace_text(&b.saved_draft);
                }
                self.save_current_draft();
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ClientEntry, EntryPresentation, UserInfo};
    use pp_state::RoomState;

    use super::*;

    fn user_entry(id: u64, text: &str, from: Option<&str>) -> ClientEntry {
        ClientEntry::User {
            id,
            text: text.into(),
            images: 0,
            from: from.map(str::to_string),
            files: None,
            at: None,
            presentation: None,
        }
    }

    #[test]
    fn b324c_p139_history_bounded_to_200_and_dedup_moves_to_newest() {
        let mut store = PromptHistoryStore::default();
        let s1 = SessionScope::new("http://127.0.0.1:4001", "u-alice", 1);
        let s2 = SessionScope::new("http://127.0.0.1:4001", "u-alice", 2);

        for i in 0..220 {
            let scope = if i % 2 == 0 { &s1 } else { &s2 };
            store.remember(scope, &format!("prompt-{i}"));
        }

        // Combined across sessions for (server, person), bounded to HISTORY_MAX (200).
        let total = store.sent_history(&s1).len() + store.sent_history(&s2).len();
        assert_eq!(total, HISTORY_MAX);
        assert_eq!(
            store.sent_history(&s1).first().map(String::as_str),
            Some("prompt-20")
        );
        assert_eq!(
            store.sent_history(&s2).last().map(String::as_str),
            Some("prompt-219")
        );

        // Identical text moves to newest only within its own session.
        store.remember(&s1, "prompt-20");
        let h1 = store.sent_history(&s1);
        assert_eq!(h1.last().map(String::as_str), Some("prompt-20"));
        assert_eq!(
            h1.iter().filter(|t| t.as_str() == "prompt-20").count(),
            1,
            "duplicate text in the same session must move rather than duplicate"
        );

        // Oversized prompts (> REMEMBER_CHARS) and blank prompts are ignored.
        let huge = "x".repeat(REMEMBER_CHARS + 1);
        store.remember(&s1, &huge);
        store.remember(&s1, "   ");
        assert_eq!(
            store.sent_history(&s1).last().map(String::as_str),
            Some("prompt-20")
        );
    }

    #[test]
    fn b324c_p139_history_isolated_by_server_person_and_conversation() {
        let mut store = PromptHistoryStore::default();
        let a_alice_1 = SessionScope::new("http://127.0.0.1:4001/", "u-alice", 1);
        let a_alice_1_norm = SessionScope::new("HTTP://127.0.0.1:4001/api", "u-alice", 1);
        let a_bob_1 = SessionScope::new("http://127.0.0.1:4001", "u-bob", 1);
        let b_alice_1 = SessionScope::new("http://127.0.0.1:4002", "u-alice", 1);
        let a_alice_2 = SessionScope::new("http://127.0.0.1:4001", "u-alice", 2);

        store.remember(&a_alice_1, "alice on server A conv 1");
        store.remember(&a_bob_1, "bob on server A conv 1");
        store.remember(&b_alice_1, "alice on server B conv 1");
        store.remember(&a_alice_2, "alice on server A conv 2");

        assert_eq!(
            store.sent_history(&a_alice_1_norm),
            vec!["alice on server A conv 1"]
        );
        assert_eq!(store.sent_history(&a_bob_1), vec!["bob on server A conv 1"]);
        assert_eq!(
            store.sent_history(&b_alice_1),
            vec!["alice on server B conv 1"]
        );
        assert_eq!(
            store.sent_history(&a_alice_2),
            vec!["alice on server A conv 2"]
        );
    }

    #[test]
    fn b324c_p139_seed_skips_other_authors_and_presented_entries_and_preserves_on_new_send() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.app.server_url = "http://127.0.0.1:4001".into();
        st.app.user = UserInfo {
            id: "u-alice".into(),
            name: "Alice".into(),
            role: "owner".into(),
            sessions: None,
        };
        let mut room = RoomState::default();
        room.header.id = 55;
        room.history_entries
            .push(user_entry(1, "pre-compaction prompt", Some("u-alice")));
        room.entries
            .insert(2, user_entry(2, "other person prompt", Some("u-bob")));
        room.entries.insert(
            3,
            ClientEntry::User {
                id: 3,
                text: "scheduled synthetic turn".into(),
                images: 0,
                from: None,
                files: None,
                at: None,
                presentation: Some(EntryPresentation {
                    entry_kind: "x.schedules.run".into(),
                    label: "Scheduled".into(),
                    summary: None,
                    clipped: None,
                    prefixed: false,
                }),
            },
        );
        room.entries.insert(4, user_entry(4, "unattributed own prompt", None));
        room.entries
            .insert(5, user_entry(5, "alice named prompt", Some("Alice")));
        room.order = vec![2, 3, 4, 5];
        st.app.rooms.insert(55, room);
        st.app.active_session = Some(55);

        assert_eq!(
            st.session_prompt_history(55),
            vec![
                "pre-compaction prompt",
                "unattributed own prompt",
                "alice named prompt"
            ]
        );

        // Sending a new prompt materializes the seeded history first so earlier turns are preserved.
        st.remember_sent_prompt(55, "fresh send");
        assert_eq!(
            st.session_prompt_history(55),
            vec![
                "pre-compaction prompt",
                "unattributed own prompt",
                "alice named prompt",
                "fresh send"
            ]
        );
    }
}
