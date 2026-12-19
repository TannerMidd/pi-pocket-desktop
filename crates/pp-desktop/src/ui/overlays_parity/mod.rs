mod agy;
mod artifacts;
mod ask_someone;
mod cleanup;
mod find;
mod history_search;
mod lightbox;
mod message;
mod people;
mod session_actions;
mod tags;
mod trust;
mod updates;
mod updates_app;
mod widgets;
mod worktree;


use rune::El;
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    push_model_picker, push_shortcuts,
};

use self::agy::{push_agy_defaults, push_agy_run_view, push_agy_runs};
use self::artifacts::push_artifact_viewer;
pub(crate) use self::artifacts::{
    artifact_browser_url, normalize_artifact_kind, open_artifact_in_viewer,
};
use self::ask_someone::push_ask_someone;
pub(crate) use self::cleanup::CleanupUiState;
use self::cleanup::push_session_cleanup;
use self::find::push_find;
use self::history_search::push_history_search;
use self::lightbox::push_image_lightbox;
use self::message::push_message_actions;
pub(crate) use self::people::render_access_mode_panel;
use self::people::{push_invite, push_people};
use self::session_actions::push_session_actions;
use self::tags::{push_edit_tags, push_filter_tags};
use self::trust::push_trust;
pub(crate) use self::updates::UpdatesUiState;
use self::updates::push_updates;
use self::worktree::push_worktree;

pub(super) const EDIT_PREFIX: &str = "__overlay__:";
pub(super) const KEY_FIND: &str = "__overlay__:find";
pub(super) const KEY_MSG_MODEL: &str = "__overlay__:msg_model";
pub(super) const KEY_EDIT_TAGS: &str = "__overlay__:edit_tags";
pub(super) const KEY_HISTORY_SEARCH: &str = "__overlay__:history_search";

/// Renders the currently active rich desktop [`Overlay`] variant, if any.
pub fn render_parity_overlay(s: &DesktopState, k: &Kit) -> Vec<El> {
    let Some(ov) = s.overlay.as_ref() else {
        return Vec::new();
    };
    let t = k.ext::<PocketTokens>();
    let mut overlays = Vec::new();

    match ov {
        Overlay::ModelPicker => push_model_picker(&mut overlays, s, k, &t),
        Overlay::Shortcuts => push_shortcuts(&mut overlays, k, &t),
        Overlay::Find => push_find(&mut overlays, s, k, &t),
        Overlay::MessageActions { entry_id } => {
            push_message_actions(&mut overlays, s, *entry_id, k, &t);
        }
        Overlay::SessionActions { session_id } => {
            push_session_actions(&mut overlays, s, *session_id, k, &t);
        }
        Overlay::ImageLightbox => push_image_lightbox(&mut overlays, s, k, &t),
        Overlay::ArtifactViewer => push_artifact_viewer(&mut overlays, s, k, &t),
        Overlay::Invite => push_invite(&mut overlays, s, k, &t),
        Overlay::People => push_people(&mut overlays, s, k, &t),
        Overlay::EditTags => push_edit_tags(&mut overlays, s, k, &t),
        Overlay::FilterTags => push_filter_tags(&mut overlays, s, k, &t),
        Overlay::AgyRuns => push_agy_runs(&mut overlays, s, k, &t),
        Overlay::AgyRunView => push_agy_run_view(&mut overlays, s, k, &t),
        Overlay::AgyDefaults => push_agy_defaults(&mut overlays, s, k, &t),
        Overlay::AskSomeone => push_ask_someone(&mut overlays, s, k, &t),
        Overlay::Updates => push_updates(&mut overlays, s, k, &t),
        Overlay::SessionCleanup => push_session_cleanup(&mut overlays, s, k, &t),
        Overlay::Worktree => push_worktree(&mut overlays, s, k, &t),
        Overlay::HistorySearch => push_history_search(&mut overlays, s, k, &t),
        Overlay::Trust => push_trust(&mut overlays, s, k, &t),
        Overlay::ClassifierHub => {
            crate::ext_ui::classifier_hub::push_classifier_hub(&mut overlays, s, k, &t);
        }
    }

    overlays
}

pub(crate) fn close_parity_overlay(st: &mut DesktopState) {
    if matches!(st.overlay, Some(Overlay::AgyRunView)) {
        st.send_command(BackendCommand::StopAgyPolling);
    }
    st.overlay = None;
    st.agy_stop_armed = false;
    st.message_sheet_edit_mode = false;
    st.message_sheet_model_picker = false;
    st.surface_text_edits
        .retain(|k, _| !k.starts_with(EDIT_PREFIX));
}

