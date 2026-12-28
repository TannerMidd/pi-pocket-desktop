//! The library, launcher and composer share a single account's list. A lookup never
//! opens the library, fetches source, or interferes with a pending edit.

use super::DesktopState;
use pp_protocol::client::widgets::{Reply, Request, Thing};
use pp_state::{WidgetBookmarks, WidgetShortcut, is_widget_id};
use std::collections::HashMap;
use uuid::Uuid;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct WidgetIndex {
    pub bookmarks: WidgetBookmarks,
    // The server sends these in descending updatedAt order. Preserve that as the tie-breaker.
    entries: Vec<WidgetShortcut>,
    pending: Option<Uuid>,
    checked: Option<f64>,
}

impl WidgetIndex {
    pub fn favorite(&self, id: &str) -> bool {
        self.bookmarks.favorites.iter().any(|it| it.id == id)
    }

    pub fn ranked<'a, T>(
        &self,
        items: &'a [T],
        id: impl Fn(&T) -> &str,
    ) -> impl Iterator<Item = (&'a T, bool)> {
        let mut rank: HashMap<&str, usize> = self
            .bookmarks
            .recent
            .iter()
            .enumerate()
            .map(|(at, id)| (id.as_str(), at + 1))
            .collect();
        for it in &self.bookmarks.favorites {
            rank.insert(&it.id, 0);
        }
        let mut ordered: Vec<_> = items
            .iter()
            .map(|it| (it, rank.get(id(it)).copied().unwrap_or(usize::MAX)))
            .collect();
        ordered.sort_by_key(|(_, rank)| *rank);
        ordered.into_iter().map(|(it, rank)| (it, rank == 0))
    }

    pub(super) fn disconnect(&mut self) {
        self.pending = None;
        self.checked = None;
    }
}

impl DesktopState {
    pub(crate) fn widget_shortcuts(&self) -> impl Iterator<Item = (&WidgetShortcut, bool)> {
        let index = &self.widget_index;
        let items = if self.app.action_available("widgets") {
            index.entries.as_slice()
        } else {
            &[]
        };
        index.ranked(items, |it| &it.id)
    }

    pub(crate) fn rail_widgets(&self) -> &[WidgetShortcut] {
        let stars = &self.widget_index.bookmarks.favorites;
        if self.app.action_available("widgets") {
            &stars[..stars.len().min(6)]
        } else {
            &[]
        }
    }

    pub(crate) fn toggle_widget_favorite(&mut self, id: &str, name: &str) {
        if !is_widget_id(id) {
            return;
        }
        let stars = &mut self.widget_index.bookmarks.favorites;
        if let Some(at) = stars.iter().position(|it| it.id == id) {
            stars.remove(at);
        } else if !name.trim().is_empty() && name.encode_utf16().count() <= 80 {
            stars.push(WidgetShortcut {
                id: id.into(),
                name: name.into(),
            });
        }
        self.save_prefs();
    }

    pub(crate) fn note_widget_open(&mut self, id: &str) {
        let recent = &mut self.widget_index.bookmarks.recent;
        if !is_widget_id(id) || recent.first().is_some_and(|it| it == id) {
            return;
        }
        recent.retain(|it| it != id);
        recent.insert(0, id.into());
        recent.truncate(50);
        self.save_prefs();
    }

    pub(super) fn forget_widget_shortcut(&mut self, id: &str) {
        self.widget_index.entries.retain(|it| it.id != id);
        self.widget_index
            .bookmarks
            .favorites
            .retain(|it| it.id != id);
        self.widget_index.bookmarks.recent.retain(|it| it != id);
        self.widget_index.disconnect();
        self.save_prefs();
    }

    /// Explicit library refreshes skip the 5-second freshness check. Requests in
    /// flight can serve all three surfaces, even if the first surface closed.
    pub(crate) fn load_widget_index(&mut self, fresh: bool) -> Option<Uuid> {
        if !self.widgets_online()
            || (!fresh && (!self.app.action_available("widgets") || self.app.user.id.is_empty()))
        {
            return None;
        }
        if let Some(ticket) = self.widget_index.pending {
            return Some(ticket);
        }
        if !fresh
            && self
                .widget_index
                .checked
                .is_some_and(|at| (0.0..5.0).contains(&(self.now_secs - at)))
        {
            return None;
        }
        let ticket = Uuid::new_v4();
        self.widget_index.pending = Some(ticket);
        self.send_widget_command(ticket, Request::List);
        Some(ticket)
    }

    pub(super) fn widget_index_result(&mut self, ticket: Uuid, reply: Option<&Reply>) {
        if self.widget_index.pending != Some(ticket) {
            return;
        }
        self.widget_index.pending = None;
        self.widget_index.checked = Some(self.now_secs);
        let Some(Reply::List(items)) = reply else {
            self.widget_index.entries.clear();
            return;
        };
        self.widget_index.entries = items
            .iter()
            .filter(|it| is_widget_id(&it.id))
            .map(|it| WidgetShortcut {
                id: it.id.clone(),
                name: it.name.clone(),
            })
            .collect();
        // A successful listing is authoritative. Drop rail labels for widgets that
        // were deleted or whose access was revoked, but never on a failed request.
        let names: HashMap<_, _> = self
            .widget_index
            .entries
            .iter()
            .map(|it| (it.id.as_str(), &it.name))
            .collect();
        let bookmarks = &mut self.widget_index.bookmarks;
        let before = (bookmarks.favorites.len(), bookmarks.recent.len());
        let mut renamed = false;
        bookmarks.favorites.retain_mut(|star| {
            let Some(&name) = names.get(star.id.as_str()) else {
                return false;
            };
            if &star.name != name {
                star.name.clone_from(name);
                renamed = true;
            }
            true
        });
        bookmarks
            .recent
            .retain(|id| names.contains_key(id.as_str()));
        if renamed || before != (bookmarks.favorites.len(), bookmarks.recent.len()) {
            self.save_prefs();
        }
    }

    /// Keep a saved rename visible without another trip through the library.
    pub(super) fn update_widget_shortcut(&mut self, thing: &Thing) {
        let index = &mut self.widget_index;
        if let Some(it) = index.entries.iter_mut().find(|it| it.id == thing.id) {
            it.name.clone_from(&thing.name);
        }
        if let Some(star) = index
            .bookmarks
            .favorites
            .iter_mut()
            .find(|it| it.id == thing.id)
            && star.name != thing.name
        {
            star.name.clone_from(&thing.name);
            self.save_prefs();
        }
    }
}
