//! A DELETE affects a person's whole widget, not just the subscription that requested it.
//! Never attach its lifetime to a page, topic change, open pane, or stream connection.
use super::{DesktopState, Reply, Request, WidgetError};
use crate::app_state::history::PersonScope;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Revocations(HashMap<Uuid, Pending>);

struct Pending {
    scope: PersonScope,
    id: String,
    failed: bool,
}

impl Revocations {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn blocked(&self, scope: &PersonScope, id: &str) -> bool {
        self.0.values().any(|r| r.id == id && r.scope == *scope)
    }

    pub(super) fn ids(&self, scope: &PersonScope) -> Vec<String> {
        let mut ids: Vec<_> = self.0.values().filter(|r| r.scope == *scope).map(|r| r.id.clone()).collect();
        ids.sort();
        ids
    }

    pub(super) fn restore(&mut self, scope: &PersonScope, id: String) {
        if !self.blocked(scope, &id) {
            self.0.insert(Uuid::new_v4(), Pending { scope: scope.clone(), id, failed: true });
        }
    }

    pub(super) fn interrupted(&mut self) {
        // The worker can discard old-generation replies. Keep the block and allow a retry.
        for pending in self.0.values_mut() {
            pending.failed = true;
        }
    }

    pub(super) fn contains(&self, ticket: Uuid) -> bool {
        self.0.contains_key(&ticket)
    }
}

impl DesktopState {
    /// None: no local block. Some(false): waiting for the server. Some(true): retry required.
    pub(crate) fn revoke_failed(&self, id: &str) -> Option<bool> {
        let records = &self.panes.revocations.0;
        if records.is_empty() {
            return None;
        }
        let scope = self.current_person_scope();
        records.values().find(|r| r.id == id && r.scope == scope).map(|r| r.failed)
    }

    pub(crate) fn retry_revoke(&mut self, id: &str) {
        if self.revoke_failed(id) == Some(true) && self.widgets_online() {
            self.begin_revoke(id);
        }
    }

    pub(super) fn begin_revoke(&mut self, id: &str) {
        let scope = self.current_person_scope();
        let ticket = Uuid::new_v4();
        let online = self.widgets_online();
        let records = &mut self.panes.revocations.0;
        records.retain(|_, r| r.id != id || r.scope != scope);
        records.insert(ticket, Pending { scope, id: id.into(), failed: !online });
        self.panes.memory.clear_live(id);
        self.save_prefs();
        if let Some(pane) = self.pane_mut(id) {
            pane.block_live();
        }
        if online {
            self.send_widget_command(ticket, Request::RevokeLive { id: id.into() });
        }
    }

    pub(super) fn revoke_result(&mut self, ticket: Uuid, result: Result<Box<Reply>, WidgetError>) {
        let Some(mut pending) = self.panes.revocations.0.remove(&ticket) else { return };
        let here = pending.scope == self.current_person_scope();
        if result.is_err() {
            pending.failed = true;
            self.panes.revocations.0.insert(ticket, pending);
            if here {
                self.app.push_notice("error", "Could not revoke live data. This device blocks it. Open the widget and retry to revoke it on the server.");
            }
        } else if here {
            if let Some(pane) = self.pane_mut(&pending.id) {
                // The server may have sent a final snapshot before processing the DELETE.
                pane.block_live();
            }
            self.save_prefs();
        }
    }
}
