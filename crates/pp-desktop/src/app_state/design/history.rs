//! One undo step per field edit, including resets. Unrelated fields retain their cursor state.
use super::{ConversationId, DesignSaveStatus, DesignSystemDraft, DesktopState};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    token: Option<(String, String)>,
    value: Option<String>,
    reset: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    last: Option<Instant>,
}

impl DesignSystemDraft {
    fn snapshot(&self, key: Option<&(String, String)>) -> Entry {
        match key {
            Some(token) => Entry {
                token: Some(token.clone()),
                value: self.values.get(token).cloned(),
                reset: self.resets.contains(token),
            },
            None => Entry {
                token: None,
                value: self.guidelines.clone(),
                reset: false,
            },
        }
    }

    pub(super) fn record(
        &mut self,
        key: Option<&(String, String)>,
        value: Option<&str>,
        reset: bool,
        typing: bool,
    ) {
        let entry = self.snapshot(key);
        if entry.value.as_deref() == value && entry.reset == reset {
            return;
        }
        let h = &mut self.history;
        let again = typing
            && h.last
                .is_some_and(|at| at.elapsed() < Duration::from_millis(1200))
            && h.undo
                .last()
                .is_some_and(|previous| previous.token == entry.token);
        if !again {
            if h.undo.len() >= 500 {
                h.undo.remove(0);
            }
            h.undo.push(entry);
        }
        h.last = typing.then(Instant::now);
        h.redo.clear();
    }

    pub(crate) fn clear_history(&mut self) {
        self.history = History::default();
    }

    pub(crate) fn history_available(&self, redo: bool) -> bool {
        !self.mode_busy
            && !self.reload_keeps_edits
            && !matches!(
                self.status,
                DesignSaveStatus::Saving | DesignSaveStatus::Conflict { .. }
            )
            && if redo {
                !self.history.redo.is_empty()
            } else {
                !self.history.undo.is_empty()
            }
    }
}

impl DesktopState {
    pub(crate) fn design_system_history(&mut self, id: ConversationId, redo: bool) {
        if self.app.active_session != Some(id) || !self.design_system_can_edit() {
            return;
        }
        let Some(draft) = self
            .design
            .system_drafts
            .get_mut(&id)
            .filter(|d| d.history_available(redo))
        else {
            return;
        };
        let history = &mut draft.history;
        history.last = None;
        let entry = if redo {
            history.redo.pop()
        } else {
            history.undo.pop()
        }
        .unwrap();
        let previous = draft.snapshot(entry.token.as_ref());
        if redo {
            draft.history.undo.push(previous);
        } else {
            draft.history.redo.push(previous);
        }
        if let Some(key) = entry.token {
            self.design
                .system_value_edits
                .remove(&(id, key.0.clone(), key.1.clone()));
            draft.values.remove(&key);
            draft.resets.remove(&key);
            if entry.reset {
                draft.resets.insert(key);
            } else if let Some(text) = entry.value {
                draft.values.insert(key, text);
            }
        } else {
            self.design.system_guidelines_edits.remove(&id);
            draft.guidelines = entry.value;
        }
        self.design.system_discard_asked = None;
        draft.status = DesignSaveStatus::Idle;
    }
}
