//! Opens a file of a session in the Files viewer, from a link in a reply (P-104).

use pp_protocol::types::ConversationId;
use pp_state::{AppAction, InspectorTab};

use super::DesktopState;

impl DesktopState {
    /// Shows `path` of session `conv_id` in the Files tab, as a press on its row in the file list
    /// does (`web/ui.js` `openFile`). A session that is not the open one opens first. When `line`
    /// is `Some(n)` (`n >= 1`), the file viewer scrolls to and marks that line (X-58).
    pub fn open_file_in_viewer(&mut self, conv_id: ConversationId, path: &str, line: Option<u32>) {
        let path = path.trim();
        if path.is_empty() {
            return;
        }
        let target_line = line.filter(|&l| l > 0);
        if self.app.active_session != Some(conv_id) {
            self.select_session(conv_id);
        }
        self.dispatch(AppAction::ViewFile {
            id: conv_id,
            path: path.to_owned(),
        });
        if let Some(room) = self.app.rooms.get_mut(&conv_id) {
            room.selected_file_path = Some(path.to_owned());
            room.selected_file_line = target_line;
        }
        if target_line.is_some() {
            self.file_viewer_preview.remove(&conv_id);
        }
        self.file_viewer_jump_gen = self.file_viewer_jump_gen.wrapping_add(1);
        self.bump_file_viewer_ui();
        if self.app.inspector != InspectorTab::Files {
            self.open_inspector(InspectorTab::Files);
        }
    }
}

#[cfg(test)]
mod tests {
    use pp_state::InspectorTab;

    use crate::app_state::DesktopState;

    #[test]
    fn b115b_open_file_in_viewer_selects_the_file_and_opens_files() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let conv = st.app.active_session.expect("demo session");
        st.app.inspector = InspectorTab::None;
        st.open_file_in_viewer(conv, "src/app.ts", Some(7));
        assert_eq!(st.app.inspector, InspectorTab::Files);
        assert_eq!(
            st.app.rooms[&conv].selected_file_path.as_deref(),
            Some("src/app.ts")
        );
        // Open already: a second link keeps the tab open (no toggle).
        st.open_file_in_viewer(conv, "docs/plan.md", None);
        assert_eq!(st.app.inspector, InspectorTab::Files);
        assert_eq!(
            st.app.rooms[&conv].selected_file_path.as_deref(),
            Some("docs/plan.md")
        );
    }
}
