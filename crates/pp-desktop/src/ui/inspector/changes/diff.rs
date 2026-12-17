use rune::{
    El, col,
};
use rune_kit::diff::DiffView;
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use super::super::widgets::empty_state;

pub(super) fn render_diff_area(
    s: &DesktopState,
    no_changed_files: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if !s.diff_state.files().is_empty() {
        col()
            .key("changes-diff-host")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(
                DiffView::new(
                    |st: &DesktopState| &st.diff_state,
                    |st: &mut DesktopState| &mut st.diff_state,
                )
                .key("inspector-diff")
                .scroll_bar(true)
                .build(s, k),
            )
    } else {
        empty_state(
            if no_changed_files {
                "No changes to review"
            } else {
                "Select a file to inspect its diff"
            },
            if no_changed_files {
                "Edits made by Pi or in your workspace will appear here."
            } else {
                "Click any modified file above to load its unified or split diff."
            },
            k,
            t,
        )
    }
}
