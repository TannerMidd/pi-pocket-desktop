//! What the prefs file keeps for each server and person (T-45): the Mark unread list (X-142),
//! the seen `since` (X-82), prompt history and drafts (X-154), uploaded attachments (X-62), viewed
//! diff marks and the diff layout (X-93). A scope is the server origin and the person id, never a
//! token (web `person-storage.js`).
//!
//! History and drafts of every scope live in their stores ([`super::history`],
//! [`super::composer::ScopedDrafts`]). The seen clock, the viewed marks, and the attachments are
//! live only for the scope on screen (`KeptScopes::live`); the other scopes wait in
//! `KeptScopes::scopes` until a `hello` of theirs puts them back.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use pp_protocol::types::UploadedAttachment;
use pp_state::{DiffLayout, KeptAttachment, LocalPrefs, ScopedPrefs};

use super::history::PersonScope;
use super::{DesktopState, PendingAttachment};

/// The kept state of the scopes that are not on screen, and the scope that is.
#[derive(Debug, Default)]
pub(crate) struct KeptScopes {
    /// Seen clock, viewed marks, and attachments of the scopes not on screen.
    scopes: HashMap<PersonScope, ScopedPrefs>,
    /// The scope whose seen clock, viewed marks, and attachments are in the live state.
    live: Option<PersonScope>,
    /// The fingerprint of the kept state at the last save (`None` before the first look).
    saved: Cell<Option<u64>>,
}

pub(crate) fn diff_layout_name(layout: DiffLayout) -> &'static str {
    match layout {
        DiffLayout::Auto => "auto",
        DiffLayout::Unified => "unified",
        DiffLayout::Split => "split",
    }
}

pub(crate) fn diff_layout_from_name(name: &str) -> Option<DiffLayout> {
    match name {
        "auto" => Some(DiffLayout::Auto),
        "unified" => Some(DiffLayout::Unified),
        "split" => Some(DiffLayout::Split),
        _ => None,
    }
}

fn hash_one(value: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// An order-free fingerprint of a set: the same items give the same value in any order.
fn hash_set<T: Hash>(items: impl IntoIterator<Item = T>) -> u64 {
    items
        .into_iter()
        .fold(0u64, |acc, item| acc.wrapping_add(hash_one(item)))
}

impl DesktopState {
    /// Loads the scoped parts of `prefs` (T-45). The history and drafts of every scope go to
    /// their stores at once; the rest waits for a `hello` of its scope.
    pub(crate) fn load_kept_prefs(&mut self, prefs: &LocalPrefs) {
        if let Some(layout) = prefs.diff_layout.as_deref().and_then(diff_layout_from_name) {
            self.app.diff_layout = layout;
        }
        for kept in &prefs.scopes {
            if !kept.has_safe_key() {
                continue;
            }
            let person = PersonScope {
                server_origin: kept.origin.clone(),
                person_id: kept.person.clone(),
            };
            self.composer_input
                .history_mut()
                .import(person.clone(), kept.history.clone());
            self.composer_input.drafts_mut().import(
                &person,
                kept.drafts.clone(),
                kept.draft_quotes.clone(),
            );
            let rest = ScopedPrefs {
                history: Vec::new(),
                drafts: HashMap::new(),
                draft_quotes: HashMap::new(),
                ..kept.clone()
            };
            if !rest.is_empty() {
                self.kept.scopes.insert(person, rest);
            }
        }
    }

    /// `true` when the live scope has a safe `(origin, person)` key that `LocalPrefs::scopes` keeps.
    pub(crate) fn has_safe_live_scope(&self) -> bool {
        self.kept.live.as_ref().is_some_and(|live| {
            !live.person_id.trim().is_empty()
                && pp_state::normalize_origin(&live.server_origin).as_deref()
                    == Some(live.server_origin.as_str())
        })
    }

    /// Reconciles a kept look id against the server's listed themes at `hello` (X-229).
    /// A usable stylesheet server theme is chosen; a missing or unusable one falls back to
    /// Pocket and keeps nothing.
    fn apply_kept_server_look(&mut self, wanted: Option<String>) {
        let Some(id) = wanted else {
            return;
        };
        if let Some(builtin) = pp_state::ThemeLook::from_id(&id) {
            self.app.look = builtin;
            self.theme_ui.server_look = None;
            return;
        }
        if self
            .server_theme(&id)
            .is_some_and(|theme| theme.usable && !theme.css.is_empty())
        {
            self.app.look = pp_state::ThemeLook::Pocket;
            self.theme_ui.server_look = Some(id);
            self.request_theme_stylesheets();
        } else {
            self.app.look = pp_state::ThemeLook::Pocket;
            self.theme_ui.server_look = None;
            self.save_prefs();
        }
    }

    /// After a `hello`: puts back what the prefs keep for this server and person (seen `since`,
    /// Mark unread, viewed marks, attachments, server look). A reconnect of the same scope still
    /// drops a server look that disappeared from the server.
    pub fn restore_kept_scope(&mut self) {
        let current = self.current_person_scope();
        if current.person_id.is_empty() {
            let pending = self.theme_ui.server_look.take();
            self.apply_kept_server_look(pending);
            return;
        }
        if self.kept.live.as_ref() == Some(&current) {
            let active = self.theme_ui.server_look.clone();
            self.apply_kept_server_look(active);
            return;
        }
        let pending_unscoped = if self.kept.live.is_some() {
            self.stash_kept_scope();
            None
        } else {
            self.theme_ui.server_look.take()
        };
        let mut kept_look = None;
        if let Some(kept) = self.kept.scopes.remove(&current) {
            self.app
                .seen_clock
                .restore(kept.seen_since, kept.unread.iter().copied());
            if !kept.viewed_diffs.is_empty() || !kept.viewed_diff_keys.is_empty() {
                self.app.viewed_diffs = kept.viewed_diffs.into_iter().collect();
                self.app.viewed_diff_keys = kept.viewed_diff_keys.into_iter().collect();
                self.app.stale_viewed_diffs.clear();
            }
            if !kept.pinned_sessions.is_empty() {
                self.app.set_pinned_sessions(kept.pinned_sessions);
            }
            if !kept.closed_groups.is_empty() {
                let quiet_open = kept
                    .closed_groups
                    .iter()
                    .any(|k| k == pp_state::QUIET_OPEN_PREF_KEY);
                self.app.set_sidebar_closed_groups(kept.closed_groups);
                self.quiet_expanded = quiet_open;
            }
            for (conv_id, files) in kept.attachments {
                for file in files {
                    self.restore_attachment(conv_id, file);
                }
            }
            if self.app.active_session.is_some() {
                self.pending_attachments.show(self.app.active_session);
            }
            kept_look = kept.look;
            self.widget_index.bookmarks = kept.widget_bookmarks;
            self.widget_index.bookmarks.trim();
            self.restore_widgets(kept.widgets);
            self.setup.step = kept.setup_step;
            self.app.show_workspace(kept.workspace);
        }
        self.kept.live = Some(current);
        self.apply_kept_server_look(kept_look.or(pending_unscoped));
    }

    fn restore_attachment(
        &mut self,
        conv_id: pp_protocol::types::ConversationId,
        file: KeptAttachment,
    ) {
        if file.path.is_empty()
            || self
                .pending_attachments
                .of(conv_id)
                .iter()
                .any(|a| a.uploaded.as_ref().is_some_and(|u| u.path == file.path))
        {
            return;
        }
        let local_id = self.next_attachment_id;
        self.next_attachment_id = self.next_attachment_id.saturating_add(1);
        let filename = if file.name.is_empty() {
            file.path
                .rsplit('/')
                .next()
                .unwrap_or("attachment")
                .to_string()
        } else {
            file.name.clone()
        };
        self.pending_attachments
            .of_mut(conv_id)
            .push(PendingAttachment {
                local_id,
                filename,
                mime: file.mime.clone(),
                size: file.size,
                uploading: false,
                error: None,
                uploaded: Some(UploadedAttachment {
                    path: file.path,
                    name: file.name,
                    mime: file.mime,
                    size: file.size,
                }),
                preview_key: None,
            });
    }

    /// Before the state of a server is forgotten: keeps the live scope's seen clock, viewed
    /// marks, and attachments for a later `hello` of that scope, and clears the viewed marks.
    pub(crate) fn stash_kept_scope(&mut self) {
        let Some(live) = self.kept.live.take() else {
            return;
        };
        let kept = self.live_scope_prefs(&live);
        *self.widget_index = Default::default();
        self.app.viewed_diffs.clear();
        self.app.viewed_diff_keys.clear();
        self.app.stale_viewed_diffs.clear();
        if !self.app.pinned_sessions.is_empty() {
            self.app.pinned_sessions.clear();
            self.app.sessions_rev = self.app.sessions_rev.wrapping_add(1);
        }
        self.app.set_sidebar_closed_groups(std::iter::empty());
        self.quiet_expanded = false;
        self.app.show_workspace(None);
        self.theme_ui.server_look = None;
        if kept.is_empty() {
            self.kept.scopes.remove(&live);
        } else {
            self.kept.scopes.insert(live, kept);
        }
    }

    /// The seen clock, viewed marks, and attachments of the live state, as the scope `person`.
    fn live_scope_prefs(&self, person: &PersonScope) -> ScopedPrefs {
        let (seen_since, unread) = self.app.seen_clock.kept();
        let mut viewed_diffs: Vec<String> = self.app.viewed_diffs.iter().cloned().collect();
        viewed_diffs.sort();
        let mut viewed_diff_keys: Vec<String> = self.app.viewed_diff_keys.iter().cloned().collect();
        viewed_diff_keys.sort();
        let mut attachments: HashMap<_, Vec<KeptAttachment>> = HashMap::new();
        for (conv_id, file) in self.pending_attachments.uploaded() {
            attachments
                .entry(conv_id)
                .or_default()
                .push(KeptAttachment {
                    path: file.path.clone(),
                    name: file.name.clone(),
                    mime: file.mime.clone(),
                    size: file.size,
                });
        }
        let mut closed_groups = self.app.sidebar_closed_groups();
        if self.quiet_expanded {
            closed_groups.push(pp_state::QUIET_OPEN_PREF_KEY.to_string());
        }
        ScopedPrefs {
            origin: person.server_origin.clone(),
            person: person.person_id.clone(),
            seen_since,
            unread,
            viewed_diffs,
            viewed_diff_keys,
            attachments,
            look: self.theme_ui.server_look.clone(),
            pinned_sessions: self.app.pinned_sessions.clone(),
            closed_groups,
            setup_step: self.kept_setup_step(),
            workspace: self.app.workspace.clone(),
            widgets: self.kept_widgets(),
            widget_bookmarks: self.widget_index.bookmarks.clone(),
            ..ScopedPrefs::default()
        }
    }

    /// Every scope for `LocalPrefs::scopes`: the scopes not on screen, the live one, and the
    /// history and drafts of all. Scopes whose key is not a bare origin and a person id are left
    /// out, so no token reaches the file.
    pub(crate) fn kept_scopes_for_prefs(&self) -> Vec<ScopedPrefs> {
        let mut all: HashMap<PersonScope, ScopedPrefs> = self.kept.scopes.clone();
        if let Some(live) = &self.kept.live {
            all.insert(live.clone(), self.live_scope_prefs(live));
        }
        for (person, history) in self.composer_input.history().export() {
            all.entry(person.clone())
                .or_insert_with(|| ScopedPrefs {
                    origin: person.server_origin.clone(),
                    person: person.person_id.clone(),
                    ..ScopedPrefs::default()
                })
                .history = history;
        }
        for (person, (drafts, quotes)) in self.composer_input.drafts().export() {
            let kept = all.entry(person.clone()).or_insert_with(|| ScopedPrefs {
                origin: person.server_origin.clone(),
                person: person.person_id.clone(),
                ..ScopedPrefs::default()
            });
            kept.drafts = drafts;
            kept.draft_quotes = quotes;
        }
        let live = self.kept.live.clone();
        let mut out: Vec<ScopedPrefs> = all
            .into_values()
            .filter(|s| s.has_safe_key() && !s.is_empty())
            .collect();
        // The scope on screen goes last: the cap drops the first ones.
        out.sort_by(|a, b| {
            let a_live = live
                .as_ref()
                .is_some_and(|l| l.server_origin == a.origin && l.person_id == a.person);
            let b_live = live
                .as_ref()
                .is_some_and(|l| l.server_origin == b.origin && l.person_id == b.person);
            a_live
                .cmp(&b_live)
                .then_with(|| a.origin.cmp(&b.origin))
                .then_with(|| a.person.cmp(&b.person))
        });
        out
    }

    /// The unscoped `viewed_diff_files`: only before a `hello` named the scope (old marks that
    /// no scope claimed yet).
    pub(crate) fn unscoped_viewed_for_prefs(&self) -> HashMap<String, bool> {
        if self.kept.live.is_some() {
            return HashMap::new();
        }
        self.app
            .viewed_diffs
            .iter()
            .map(|p| (p.clone(), true))
            .collect()
    }

    /// The unscoped `pinned_sessions`: only before a safe `(origin, person)` scope is live
    /// (legacy pins not yet claimed by a scope, in exact user order, P-016).
    pub(crate) fn unscoped_pinned_for_prefs(&self) -> Vec<pp_protocol::types::ConversationId> {
        if self.has_safe_live_scope() {
            return Vec::new();
        }
        self.app.pinned_sessions.clone()
    }

    /// A fingerprint of the state that the prefs keep but no save call follows: the seen clock,
    /// viewed marks, uploaded attachments, prompt history, pin order, and the diff layout.
    fn kept_fingerprint(&self) -> u64 {
        let clock = &self.app.seen_clock;
        hash_one((
            clock.since,
            hash_set(clock.unread.iter()),
            hash_set(self.app.viewed_diffs.iter()),
            hash_set(self.app.viewed_diff_keys.iter()),
            hash_set(
                self.pending_attachments
                    .uploaded()
                    .map(|(id, f)| (id, &f.path)),
            ),
            self.composer_input.history().rev(),
            diff_layout_name(self.app.diff_layout),
            self.theme_ui.server_look.as_deref(),
            (&self.app.pinned_sessions, &self.app.workspace),
            hash_set(
                self.app
                    .expanded_groups
                    .iter()
                    .filter(|k| k.starts_with(pp_state::SIDEBAR_GROUP_KEY_PREFIX)),
            ),
            (self.quiet_expanded, self.panes.saved.mark),
            &self.kept.live,
        ))
    }

    /// Notes the kept state as saved (called with each save).
    pub(crate) fn note_kept_saved(&self) {
        self.kept.saved.set(Some(self.kept_fingerprint()));
    }

    /// Saves the prefs when the kept state changed since the last save (a Mark unread, a viewed
    /// mark, an upload, a sent prompt, a diff layout). The writer debounces the save.
    pub(crate) fn save_prefs_if_kept_changed(&self) {
        if self.app.demo_mode || !self.prefs_saver.is_enabled() {
            return;
        }
        let now = self.kept_fingerprint();
        match self.kept.saved.get() {
            None => self.kept.saved.set(Some(now)),
            Some(saved) if saved != now => self.save_prefs(),
            Some(_) => {}
        }
    }
}
