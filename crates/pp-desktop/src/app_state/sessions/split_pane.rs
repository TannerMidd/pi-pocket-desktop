//! Split pane: open and close the second session pane.

use super::super::DesktopState;

impl DesktopState {
    pub fn toggle_split_pane(&mut self) {
        if self.app.split_session.is_some() {
            self.app.split_session = None;
            return;
        }
        // Pick the best secondary session (first non-active, non-archived session)
        let candidate = self
            .app
            .ordered_sessions_for_shortcuts()
            .into_iter()
            .find(|s| Some(s.id) != self.app.active_session)
            .map(|s| s.id);
        if let Some(cid) = candidate {
            self.app.split_session = Some(cid);
        } else {
            self.app
                .push_notice("info", "Open another session to use split view");
        }
    }
}
