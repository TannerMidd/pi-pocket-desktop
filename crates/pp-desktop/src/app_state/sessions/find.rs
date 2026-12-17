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
        if let Some(room) = self.app.rooms.get(&id)
            && let Some(&first_id) = room.order.first()
            && first_id > 1
            && !self.find_loading_history
        {
            self.find_loading_history = true;
            self.send_command(BackendCommand::LoadEarlierContext {
                id,
                before: first_id,
                from: Some(200),
            });
        }
    }
}
