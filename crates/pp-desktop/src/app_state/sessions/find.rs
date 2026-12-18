//! In-transcript Find: open it and page in the history it searches.

use crate::worker::BackendCommand;

use super::super::{DesktopState, Overlay};

impl DesktopState {
    /// Opens in-transcript Find and fires `LoadEarlierContext` if earlier entries can be loaded.
    pub fn open_find(&mut self, initial_query: &str) {
        let Some(id) = self.app.active_session else {
            return;
        };
        if !initial_query.is_empty() {
            self.find_query = initial_query.to_string();
        }
        self.find_selected_idx = 0;
        self.open_overlay(Overlay::Find);
        if let Some(before) = self.app.rooms.get(&id).and_then(pp_state::earlier_anchor)
            && !self.find_loading_history
        {
            self.find_loading_history = true;
            self.send_command(BackendCommand::LoadEarlierContext {
                id,
                before,
                rows: Some(200),
            });
        }
    }
}
