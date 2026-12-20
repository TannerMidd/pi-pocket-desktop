use pp_protocol::ConversationId;
use pp_state::{AppAction, InspectorTab};
use rune::{El, IntersectionSpec, Tx, WakeKey};

use super::{DesktopState, normalized_peek_ids};

const SETTLE: f64 = 0.250;
const WAKE: WakeKey = WakeKey::new(0x0050_4545_4B53);
const MAX_LIVE: usize = 20;

/// A worker can be visible in both the team bar and another session's tile.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum PeekTarget {
    Tile(ConversationId),
    Agent(ConversationId, ConversationId),
    Team(ConversationId, ConversationId),
    Summary(ConversationId, ConversationId),
}

impl PeekTarget {
    pub(crate) fn watch(self, el: El) -> El {
        // The window root also intersects every ancestor scroll and clip rectangle.
        el.on_intersection(
            IntersectionSpec::default(),
            move |s: &mut DesktopState, entry, tx| {
                s.update_peek_visibility(self, entry.is_intersecting, tx);
            },
        )
        .on_unmount(move |s: &mut DesktopState, tx| {
            s.update_peek_visibility(self, false, tx);
        })
    }
}

#[derive(Default)]
pub(crate) struct PeekVisibility {
    visible: Vec<PeekTarget>,
    whole_subjects: std::collections::HashSet<ConversationId>,
    due: Option<f64>,
    refocus: bool,
    pub(crate) revision: u64,
}

impl PeekVisibility {
    pub(crate) fn subject_visible(&self, id: ConversationId) -> bool {
        self.whole_subjects.contains(&id)
    }

    pub(crate) fn subject(&mut self, id: ConversationId, whole: bool) {
        let changed = if whole {
            self.whole_subjects.insert(id)
        } else {
            self.whole_subjects.remove(&id)
        };
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub(crate) fn tile_visible(&self, id: ConversationId) -> bool {
        self.visible.contains(&PeekTarget::Tile(id))
    }

    pub(super) fn set_visible(&mut self, target: PeekTarget, shown: bool) -> bool {
        match (shown, self.visible.iter().position(|item| *item == target)) {
            (true, None) => self.visible.push(target),
            (false, Some(index)) => {
                self.visible.remove(index);
            }
            _ => return false,
        }
        self.revision = self.revision.wrapping_add(1);
        true
    }

    fn settle(&mut self, now: f64, tx: &mut Tx) {
        let due = now + SETTLE;
        self.due = Some(due);
        tx.wake_at_key(WAKE, due);
    }
}

impl DesktopState {
    fn can_sync_peeks(&self) -> bool {
        !self.app.demo_mode
            && self.cmd_tx.is_some()
            && self.app.connection_id.is_some()
            && self.supports_peeks()
    }

    pub(super) fn update_peek_visibility(&mut self, target: PeekTarget, shown: bool, tx: &mut Tx) {
        if self.peek_visibility.set_visible(target, shown) && self.can_sync_peeks() {
            self.peek_visibility.settle(tx.clock(), tx);
        }
    }

    pub(crate) fn toggle_peeks(&mut self) {
        if self.app.inspector == InspectorTab::Peeks {
            self.open_inspector(InspectorTab::Peeks);
        } else if self.supports_peeks() || self.peeks_enabled {
            self.peeks_enabled = !self.peeks_enabled;
            if !self.peeks_enabled {
                self.sync_peeks_subscription();
            }
            self.save_prefs();
        }
    }

    pub(crate) fn peeks_focus_changed(&mut self) {
        self.peek_visibility.refocus = self.window_focused;
        self.peek_visibility.due = None;
        if !self.window_focused {
            self.sync_peeks_subscription();
        }
    }

    pub(crate) fn tick_peeks(&mut self, now: f64, tx: &mut Tx) {
        if !self.can_sync_peeks() {
            self.peek_visibility.refocus = false;
            if self.peek_visibility.due.take().is_some() {
                tx.cancel_wake(WAKE);
            }
            return;
        }
        if std::mem::take(&mut self.peek_visibility.refocus) {
            self.peek_visibility.settle(now, tx);
        }
        if self.peek_visibility.due.is_some_and(|due| now >= due) {
            self.peek_visibility.due = None;
            self.sync_peeks_subscription();
        }
    }

    pub(crate) fn wanted_peek_ids(&self) -> Vec<ConversationId> {
        use PeekTarget::*;
        let Some(lead) = self.app.active_session else {
            return Vec::new();
        };
        if !self.supports_peeks() || !self.window_focused || self.workspace_board.is_some() {
            return Vec::new();
        }
        let mut ids = Vec::new();
        let visible = &self.peek_visibility.visible;
        // Reserve room for all visible sessions before adding their displayed workers.
        if self.peeks_enabled || self.app.inspector == InspectorTab::Peeks {
            let tiles: Vec<_> = self
                .peek_slots
                .borrow()
                .iter()
                .copied()
                .filter(|id| *id != lead && visible.contains(&Tile(*id)))
                .take(MAX_LIVE)
                .collect();
            ids.extend_from_slice(&tiles);
            for sid in tiles {
                if let Some(peek) = self.app.peeks.get(&sid) {
                    ids.extend(
                        crate::ui::inspector::peek_agent_ids(peek)
                            .into_iter()
                            .filter(|id| visible.contains(&Agent(sid, *id))),
                    );
                }
            }
        }
        ids.extend(visible.iter().filter_map(|item| match *item {
            Team(parent, id) | Summary(parent, id) if parent == lead => Some(id),
            _ => None,
        }));
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| seen.insert(*id));
        ids.truncate(MAX_LIVE);
        ids
    }

    pub(super) fn sync_peeks_subscription(&mut self) {
        if !self.can_sync_peeks()
            || self.peek_visibility.refocus
            || self.peek_visibility.due.is_some()
        {
            return;
        }
        let ids = self.wanted_peek_ids();
        let key = normalized_peek_ids(&ids);
        if self.last_peeks_sent.as_deref().unwrap_or_default() != key.as_slice() {
            self.dispatch(AppAction::SubscribePeeks(ids));
        }
    }
}
