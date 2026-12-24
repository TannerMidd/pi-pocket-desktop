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

use rune::{El, ScrollSpec, col, row};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::worker::BackendCommand;

use crate::ui::overlays::{OverlayGeometry, push_model_picker, push_shortcuts};

use self::agy::{push_agy_defaults, push_agy_run_view, push_agy_runs};
use self::artifacts::push_artifact_viewer;
pub(crate) use self::artifacts::{
    artifact_browser_url, can_delete_artifact, normalize_artifact_kind, open_artifact_in_viewer,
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

fn sections() -> El {
    col().w_full().min_w(0.0).px(28.0).py(24.0).gap(18.0)
}

// Only the body gives up height when the window cannot fit the preferred size.
fn scroll_body(key: &str, height: f32, content: El, k: &Kit) -> El {
    col()
        .key(key)
        .w_full()
        .h(height)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(content)
        .pocket_scroll_bar(k)
}

fn action_footer(t: &PocketTokens) -> El {
    row()
        .w_full()
        .px(28.0)
        .py(16.0)
        .gap(12.0)
        .flex_wrap()
        .items_center()
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
}

/// Renders the currently active rich desktop [`Overlay`] variant, if any.
pub fn render_parity_overlay(s: &DesktopState, k: &Kit, geometry: OverlayGeometry) -> Vec<El> {
    let Some(ov) = s.overlay.as_ref() else {
        return Vec::new();
    };
    let t = k.ext::<PocketTokens>();
    let mut overlays = Vec::new();

    match ov {
        Overlay::ModelPicker => push_model_picker(&mut overlays, s, k, &t, geometry),
        Overlay::Shortcuts => push_shortcuts(&mut overlays, s, k, &t),
        Overlay::Find => push_find(&mut overlays, s, k, &t),
        Overlay::MessageActions { entry_id } => {
            push_message_actions(&mut overlays, s, *entry_id, k, &t);
        }
        Overlay::SessionActions { session_id } => {
            push_session_actions(&mut overlays, s, *session_id, k, &t);
        }
        Overlay::ImageLightbox => push_image_lightbox(&mut overlays, s, k, &t),
        Overlay::ArtifactViewer => push_artifact_viewer(&mut overlays, s, k, &t),
        Overlay::ArtifactConfirm(target) => {
            artifacts::push_artifact_confirmation(&mut overlays, target, k, &t);
        }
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
        Overlay::Workspaces => crate::ui::workspaces::push_switcher(&mut overlays, s, k, &t),
        Overlay::WorkspaceStart { id, home } => {
            crate::ui::workspaces::push_start(&mut overlays, s, id, *home, k, &t);
        }
        Overlay::Workspace => crate::ui::workspaces::push_sheet(&mut overlays, s, k, &t),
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

#[cfg(test)]
mod dialog_layout_tests {
    use pp_protocol::types::{AskSomeoneQuestion, ShareView, SharesResponse, UserSummary};
    use rune::{A11yAuditRule, Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::json;

    use crate::app_state::{ArtifactViewerState, DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;

    const VIEWPORTS: [(f32, f32); 3] = [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)];

    fn populated_state(overlay: Overlay) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.app.users = vec![UserSummary {
            id: "u-guest".into(),
            name: "Alex Rivera".into(),
            role: "guest".into(),
            avatar: None,
            online: true,
            last_seen: None,
            sessions: None,
        }];
        st.app
            .session_tags
            .insert(101, vec!["desktop".into(), "priority".into()]);
        st.app
            .session_tags
            .insert(102, vec!["backend".into(), "polish".into()]);
        st.tag_edit_ids = vec![101];
        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.ask_someone_questions = vec![
                AskSomeoneQuestion {
                    id: "q-sent".into(),
                    conversation: 101,
                    by: None,
                    title: "API contract review".into(),
                    text: "Does the new endpoint support cursor pagination?".into(),
                    status: "sent".into(),
                    link: Some(json!("https://pocket.example.test/ask/q-sent")),
                    answer: None,
                    used: false,
                    created_at: 0,
                },
                AskSomeoneQuestion {
                    id: "q-draft".into(),
                    conversation: 101,
                    by: None,
                    title: "Release window".into(),
                    text: "Confirm the target maintenance window for staging.".into(),
                    status: "draft".into(),
                    link: None,
                    answer: None,
                    used: false,
                    created_at: 0,
                },
            ];
        }
        st.artifact_viewer = Some(ArtifactViewerState {
            conv_id: 101,
            artifact_id: "layout-spec.html".into(),
            title: "Layout Spec".into(),
            artifact_type: "text/html".into(),
            version: 1,
            versions: 2,
            content: Some("<html><body><h1>Desktop Dialogs</h1></body></html>".into()),
            loading: false,
            share_open: false,
            share_hours: Some(24),
            share_follow_newest: true,
        });
        st.app.shares.insert(
            101,
            SharesResponse {
                base: Some("https://pocket.example.test".into()),
                shares: vec![ShareView {
                    token: "tok-abc".into(),
                    id: "layout-spec.html".into(),
                    title: "Layout Spec".into(),
                    r#type: "text/html".into(),
                    version: Some(1),
                    path: "/s/tok-abc".into(),
                    created_at: 0,
                    expires_at: None,
                }],
            },
        );
        st.open_overlay(overlay);
        st
    }

    fn settle(rt: &mut Runtime<DesktopState>) {
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
    }

    #[test]
    fn parity_overlays_roomy_geometry_and_zero_overflow_across_viewports() {
        let cases: &[(&str, &str, Overlay, f32)] = &[
            ("people", "people-modal-panel", Overlay::People, 760.0),
            ("invite", "invite-modal-panel", Overlay::Invite, 760.0),
            (
                "artifact-viewer",
                "artifact-viewer-panel",
                Overlay::ArtifactViewer,
                860.0,
            ),
            (
                "image-lightbox",
                "image-lightbox-panel",
                Overlay::ImageLightbox,
                860.0,
            ),
            (
                "session-actions",
                "session-actions-panel",
                Overlay::SessionActions { session_id: 101 },
                640.0,
            ),
            ("edit-tags", "edit-tags-panel", Overlay::EditTags, 620.0),
            (
                "filter-tags",
                "filter-tags-panel",
                Overlay::FilterTags,
                620.0,
            ),
            ("trust", "project-trust-panel", Overlay::Trust, 640.0),
            ("worktree", "worktree-info-panel", Overlay::Worktree, 640.0),
            (
                "history-search",
                "history-search-panel",
                Overlay::HistorySearch,
                720.0,
            ),
            ("find", "find-in-session-panel", Overlay::Find, 760.0),
            (
                "ask-someone",
                "ask-someone-panel",
                Overlay::AskSomeone,
                760.0,
            ),
            ("updates", "updates-modal-panel", Overlay::Updates, 720.0),
            (
                "session-cleanup",
                "session-cleanup-panel",
                Overlay::SessionCleanup,
                820.0,
            ),
            ("agy-runs", "agy-runs-panel", Overlay::AgyRuns, 760.0),
            (
                "message-actions",
                "message-actions-panel",
                Overlay::MessageActions { entry_id: 1 },
                640.0,
            ),
        ];

        for (name, panel_key, overlay, min_desktop_w) in cases {
            for size in VIEWPORTS {
                let st = populated_state(overlay.clone());
                let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
                settle(&mut rt);

                let (rect, _) = rt
                    .presented(panel_key)
                    .unwrap_or_else(|| panic!("{name}: missing `{panel_key}` at {size:?}"));
                assert!(
                    rect[0] >= 0.0
                        && rect[1] >= 0.0
                        && rect[0] + rect[2] <= size.0 + 0.5
                        && rect[1] + rect[3] <= size.1 + 0.5,
                    "{name}: panel {rect:?} must stay inside viewport {size:?}"
                );
                if size.0 >= 1440.0 {
                    assert!(
                        rect[2] >= *min_desktop_w,
                        "{name}: panel width {} at {size:?} must be >= {min_desktop_w}",
                        rect[2]
                    );
                }
                assert_no_horizontal_overflow(&rt, panel_key, &format!("{name} at {size:?}"));
            }

            // Escape dismisses the overlay cleanly.
            let st = populated_state(overlay.clone());
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1440.0, 900.0),
                Env::new(true, 1.0),
            );
            settle(&mut rt);
            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
            });
            rt.frame(1.25);
            assert!(
                rt.state.overlay.is_none(),
                "{name}: Escape must dismiss overlay"
            );
        }
    }

    #[test]
    fn parity_overlays_hit_targets_and_a11y_labels() {
        // 1. Invite: roomy toggle/pills + fixed right-aligned footer + zero critical a11y issues.
        {
            let mut st = populated_state(Overlay::Invite);
            st.invite_as_owner = false;
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1440.0, 900.0),
                Env::new(true, 1.0),
            );
            settle(&mut rt);
            let owner_toggle = rt.presented("invite-owner-toggle").unwrap().0;
            let dur_pill = rt.presented("invite-dur-60").unwrap().0;
            let scroll = rt.presented("invite-scroll").unwrap().0;
            let footer = rt.presented("invite-actions-row").unwrap().0;
            assert!(
                owner_toggle[3] >= 44.0,
                "invite-owner-toggle height {} must be >= 44pt",
                owner_toggle[3]
            );
            assert!(
                dur_pill[3] >= 38.0,
                "invite-dur-60 height {} must be >= 38pt",
                dur_pill[3]
            );
            assert!(
                scroll[1] + scroll[3] <= footer[1] + 0.5,
                "invite footer must sit below scroll area"
            );
            let bad: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| {
                    matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::FocusRoleMismatch
                            | A11yAuditRule::LabelInNameMismatch
                    )
                })
                .collect();
            assert!(bad.is_empty(), "Invite a11y issues: {bad:?}");
        }

        // 2. ArtifactViewer: both preview and share tabs have roomy hit targets & clean labels.
        for share_open in [false, true] {
            let mut st = populated_state(Overlay::ArtifactViewer);
            if let Some(v) = st.artifact_viewer.as_mut() {
                v.share_open = share_open;
            }
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1440.0, 900.0),
                Env::new(true, 1.0),
            );
            settle(&mut rt);
            assert_no_horizontal_overflow(
                &rt,
                "artifact-viewer-panel",
                &format!("ArtifactViewer share_open={share_open}"),
            );
            let share_tab = rt.presented("artifact-share-tab").unwrap().0;
            let ver1 = rt.presented("art-ver-1").unwrap().0;
            assert!(share_tab[3] >= 38.0, "artifact-share-tab height >= 38pt");
            assert!(ver1[3] >= 36.0, "art-ver-1 height >= 36pt");
            if share_open {
                let copy_btn = rt.presented("share-copy-tok-abc").unwrap().0;
                assert!(copy_btn[3] >= 38.0, "share-copy height >= 38pt");
            } else {
                let copy_src = rt.presented("art-copy-src").unwrap().0;
                let open_br = rt.presented("art-open-browser").unwrap().0;
                assert!(copy_src[3] >= 38.0, "art-copy-src height >= 38pt");
                assert!(open_br[3] >= 38.0, "art-open-browser height >= 38pt");
            }
            let bad: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| {
                    matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::FocusRoleMismatch
                            | A11yAuditRule::LabelInNameMismatch
                    )
                })
                .collect();
            assert!(
                bad.is_empty(),
                "ArtifactViewer (share_open={share_open}) a11y issues: {bad:?}"
            );
        }

        // 3. FilterTags & AskSomeone hit targets & a11y.
        for (name, overlay, key, min_h) in [
            (
                "FilterTags",
                Overlay::FilterTags,
                "filter-tag-desktop",
                44.0,
            ),
            ("AskSomeone", Overlay::AskSomeone, "ask-copy-q-sent", 38.0),
        ] {
            let st = populated_state(overlay);
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1440.0, 900.0),
                Env::new(true, 1.0),
            );
            settle(&mut rt);
            let rect = rt
                .presented(key)
                .unwrap_or_else(|| panic!("{name}: missing `{key}`"))
                .0;
            assert!(
                rect[3] >= min_h,
                "{name}: `{key}` height {} must be >= {min_h}",
                rect[3]
            );
            let bad: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| {
                    matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::FocusRoleMismatch
                            | A11yAuditRule::LabelInNameMismatch
                    )
                })
                .collect();
            assert!(bad.is_empty(), "{name} a11y issues: {bad:?}");
        }
    }
}
