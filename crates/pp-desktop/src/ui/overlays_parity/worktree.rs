
use pp_state::AppAction;
use rune::{Cursor, El, ScrollSpec, TextStyle, Tx, col, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::overlays::new_session::folder_picker::{
    open_change_folder, push_change_folder_modal,
};
use crate::ui::overlays::{badge_pill, push_modal};
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};
use crate::worker::BackendCommand;

use super::close_parity_overlay;
use super::widgets::{empty_state_box, header_icon_badge, worktree_preview_banner};

// ===========================================================================
// 12. Overlay::Worktree, Overlay::HistorySearch, Overlay::Trust
// ===========================================================================

fn close_worktree_overlay(st: &mut DesktopState) {
    st.worktree_remove_busy = None;
    st.worktree_remove_dirty = None;
    st.change_folder_session = None;
    close_parity_overlay(st);
}

fn wt_kv_line(label: &str, value: &str, k: &Kit, t: &PocketTokens) -> El {
    row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(text(label).font(k.ty.small_medium).color(t.muted).w(68.0))
        .child(
            col()
                .grow(1.0)
                .fluid()
                .child(text(value).font(k.ty.mono).color(t.body).flow()),
        )
}

pub(super) fn push_worktree(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let cid = room.map(|r| r.header.id);

    if let (Some(target_cid), Some(active_cid)) = (s.change_folder_session, cid)
        && target_cid == active_cid
    {
        push_change_folder_modal(overlays, s, active_cid, k, t);
        return;
    }

    let released = room.and_then(|r| {
        r.header.worktree_released.as_ref().or_else(|| {
            s.app
                .session_by_id(r.header.id)
                .and_then(|sess| sess.worktree_released.as_ref())
        })
    });

    let mut title_col = col().grow(1.0).fluid().gap(2.0).child(
        text("Worktree Info")
            .font(TextStyle::new(15.0, 620.0).lh(19.0))
            .color(t.text)
            .truncate(),
    );
    title_col = title_col.child(
        text(room.map(|r| r.display_title()).unwrap_or("No active session"))
            .font(TextStyle::new(12.0, 420.0).lh(16.0))
            .color(t.muted)
            .truncate(),
    );

    let mut header = row()
        .w_full()
        .px(18.0)
        .py(14.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(header_icon_badge(&icons::BRANCH, t.brand, t))
        .child(title_col);

    if let Some(id) = cid
        && crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::WorktreePreview,
        )
    {
        header = header.child(sheet_button(
            row()
                .key("wt-refresh-preview")
                .min_h(24.0)
                .px(10.0)
                .py(5.5)
                .gap(5.5)
                .items_center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(t.card_raised)
                .child(icons::svg(&icons::RELOAD, 13.0, t.muted).a11y_hidden())
                .child(text("Refresh preview").font(k.ty.small_medium).color(t.text)),
            "Refresh preview",
            false,
            k,
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::LoadWorktreePreview {
                    conv_id: Some(id),
                    cwd: None,
                });
            },
        ));
    }

    header = header.child(sheet_button(
        row()
            .key("modal-close-Worktree Info")
            .size(28.0, 28.0)
            .center()
            .radius(t.r_control)
            .hover_fill(t.card_raised)
            .help("Close")
            .child(icons::svg(&icons::CLOSE, 14.5, t.muted).a11y_hidden()),
        "Close",
        false,
        k,
        close_worktree_overlay,
    ));

    let mut body = col().w_full().padding(16.0).gap(12.0);
    if let Some(room) = room {
        let room_id = room.header.id;
        let current_cwd = if !room.agent.cwd.is_empty() {
            room.agent.cwd.as_str()
        } else {
            room.header.cwd.as_str()
        };

        if let Some(rel) = released {
            body = body.child(
                col()
                    .key("wt-card-released")
                    .w_full()
                    .padding(12.0)
                    .gap(6.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(badge_pill("Worktree Released", t.muted, t.well, k, t))
                    .child(
                        text(format!(
                            "Worktree released. Branch {} and this conversation stay in history.",
                            rel.branch
                        ))
                        .font(k.ty.ui_compact)
                        .color(t.text)
                        .flow(),
                    )
                    .child(
                        text("Start a new session or worker to continue.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    ),
            );
        } else if let Some(wt) = room.header.worktree.as_ref() {
            let copy_path = wt.path.clone().unwrap_or_else(|| room.header.cwd.clone());
            let busy = s
                .worktree_remove_busy
                .as_ref()
                .is_some_and(|(id, _)| *id == room_id);
            let dirty = s.worktree_remove_dirty == Some(room_id);
            let branch_for_soft = wt.branch.clone();
            let branch_for_force = wt.branch.clone();

            let remove_section = if dirty {
                let mut cancel_body = row()
                    .key("wt-remove-cancel")
                    .min_h(24.0)
                    .px(11.0)
                    .py(6.0)
                    .items_center()
                    .radius(t.r_control)
                    .fill(t.card)
                    .border(1.0, t.hair_strong)
                    .child(text("Cancel").font(k.ty.small_medium).color(if busy {
                        t.faint
                    } else {
                        t.text
                    }));
                if !busy {
                    cancel_body = cancel_body.hover_fill(t.card_raised);
                }
                let cancel_btn = sheet_button(
                    cancel_body,
                    "Cancel",
                    busy,
                    k,
                    close_worktree_overlay,
                );

                let force_label = if busy { "Removing…" } else { "Remove anyway" };
                let mut force_body = row()
                    .key("wt-remove-force")
                    .min_h(24.0)
                    .px(11.0)
                    .py(6.0)
                    .gap(5.5)
                    .items_center()
                    .radius(t.r_control)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .child(icons::svg(&icons::TRASH, 13.0, t.err).a11y_hidden())
                    .child(text(force_label).font(k.ty.small_medium).color(t.err));
                if !busy {
                    force_body = force_body.hover_fill(t.err.alpha(0.22));
                }
                let mut force_btn = sheet_button(
                    force_body,
                    force_label,
                    busy,
                    k,
                    move |st: &mut DesktopState| {
                        st.worktree_remove_busy = Some((room_id, branch_for_force.clone()));
                        st.dispatch(AppAction::RemoveWorktree {
                            id: room_id,
                            force: true,
                        });
                    },
                );
                if busy {
                    force_btn = force_btn.busy(true);
                }

                col()
                    .key("wt-remove-dirty")
                    .w_full()
                    .pt(4.0)
                    .gap(8.0)
                    .child(
                        col()
                            .w_full()
                            .padding(10.0)
                            .radius(t.r_row)
                            .fill(t.err_soft)
                            .border(1.0, t.err.alpha(0.45))
                            .child(
                                text(
                                    "The worktree has uncommitted changes. Removing it anyway loses them.",
                                )
                                .font(k.ty.small)
                                .color(t.err)
                                .flow(),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .items_center()
                            .justify_end()
                            .child(cancel_btn)
                            .child(force_btn),
                    )
            } else {
                let remove_label = if busy {
                    "Removing…"
                } else {
                    "Remove the worktree"
                };
                let mut remove_body = row()
                    .key("wt-remove-btn")
                    .min_h(24.0)
                    .px(11.0)
                    .py(6.0)
                    .gap(5.5)
                    .items_center()
                    .radius(t.r_control)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .child(icons::svg(&icons::TRASH, 13.0, t.err).a11y_hidden())
                    .child(text(remove_label).font(k.ty.small_medium).color(t.err));
                if !busy {
                    remove_body = remove_body.hover_fill(t.err.alpha(0.22));
                }
                let mut remove_btn = sheet_button(
                    remove_body,
                    remove_label,
                    busy,
                    k,
                    move |st: &mut DesktopState| {
                        st.worktree_remove_busy = Some((room_id, branch_for_soft.clone()));
                        st.worktree_remove_dirty = None;
                        st.dispatch(AppAction::RemoveWorktree {
                            id: room_id,
                            force: false,
                        });
                    },
                );
                if busy {
                    remove_btn = remove_btn.busy(true);
                }

                row()
                    .key("wt-remove-normal")
                    .w_full()
                    .pt(4.0)
                    .justify_end()
                    .child(remove_btn)
            };

            let copy_path_body = kit_focus_ring(
                row()
                    .key("wt-copy-path")
                    .min_w(24.0)
                    .min_h(24.0)
                    .px(9.0)
                    .py(4.5)
                    .gap(5.0)
                    .items_center()
                    .radius(t.r_control)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .child(icons::svg(&icons::COPY, 12.0, t.muted).a11y_hidden())
                    .child(text("Copy path").font(k.ty.small).color(t.text)),
                k,
            );
            let copy_path_btn = headless::Button::new(copy_path_body)
                .label("Copy path")
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                    tx.copy(copy_path.clone());
                    st.app.push_notice("info", "Copied worktree path");
                })
                .build();

            body = body.child(
                col()
                    .key("wt-card-active")
                    .w_full()
                    .padding(12.0)
                    .gap(6.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.brand.alpha(0.4))
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(8.0)
                            .child(badge_pill("Active Worktree", t.brand, t.brand_soft, k, t))
                            .child(copy_path_btn),
                    )
                    .child(wt_kv_line("Branch", &wt.branch, k, t))
                    .child(wt_kv_line(
                        "Path",
                        wt.path.as_deref().unwrap_or(&room.header.cwd),
                        k,
                        t,
                    ))
                    .child(wt_kv_line("Source", &wt.source, k, t))
                    .child(
                        text(
                            "Deletes the worktree folder and returns to the original folder. The branch and commits stay.",
                        )
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                    )
                    .child(remove_section),
            );
        } else {
            body = body.child(
                col()
                    .key("wt-card-standard")
                    .w_full()
                    .padding(12.0)
                    .gap(6.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        text("Standard Workspace Checkout")
                            .font(k.ty.ui_medium)
                            .color(t.text),
                    )
                    .child(wt_kv_line("Folder", current_cwd, k, t))
                    .child(wt_kv_line(
                        "Git Repo",
                        match room.header.in_repository {
                            Some(true) => "Yes",
                            Some(false) => "No",
                            None => "Unknown",
                        },
                        k,
                        t,
                    )),
            );
        }

        if released.is_none() {
            let change_folder_btn = sheet_button(
                row()
                    .key("wt-change-folder-btn")
                    .min_h(24.0)
                    .px(10.0)
                    .py(5.5)
                    .gap(5.5)
                    .items_center()
                    .radius(t.r_control)
                    .fill(t.card)
                    .border(1.0, t.hair_strong)
                    .hover_fill(t.card_raised)
                    .child(icons::svg(&icons::FOLDER, 13.0, t.muted).a11y_hidden())
                    .child(text("Change folder…").font(k.ty.small_medium).color(t.text)),
                "Change folder…",
                false,
                k,
                move |st: &mut DesktopState| {
                    open_change_folder(st, room_id);
                },
            );

            body = body.child(
                col()
                    .key("wt-card-cwd")
                    .w_full()
                    .padding(12.0)
                    .gap(8.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(8.0)
                            .child(
                                col()
                                    .grow(1.0)
                                    .fluid()
                                    .gap(2.0)
                                    .child(
                                        text("Working Directory")
                                            .font(k.ty.ui_medium)
                                            .color(t.text),
                                    )
                                    .child(
                                        text(current_cwd)
                                            .font(k.ty.mono)
                                            .color(t.muted)
                                            .flow(),
                                    ),
                            )
                            .child(change_folder_btn),
                    ),
            );
        }

        if let Some(preview) = room.worktree_preview.as_ref() {
            body = body.child(
                col()
                    .key("wt-card-preview")
                    .w_full()
                    .gap(6.0)
                    .child(
                        text("LIVE WORKTREE PREVIEW")
                            .font(k.ty.small_medium)
                            .color(t.faint),
                    )
                    .child(worktree_preview_banner(preview, k, t)),
            );
        }
    } else {
        body = body.child(empty_state_box(
            "No active session",
            "Open a session to inspect git worktree details.",
            k,
            t,
        ));
    }

    let card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("worktree-scroll")
            .w_full()
            .h(380.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .pocket_scroll_bar(k),
    );

    push_modal(
        overlays,
        "worktree-info",
        560.0,
        500.0,
        false,
        t,
        card,
        close_worktree_overlay,
    );
}

#[cfg(test)]
mod b111b_tests {
    use pp_protocol::types::{FsBrowseResponse, FsDir, SessionWorktree};
    use pp_state::{AppAction, RoomState};
    use rune::{Env, Runtime};
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::{BackendCommand, BackendEvent};

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn worktree_state() -> (
        DesktopState,
        tokio_mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.active_session = Some(101);
        let mut room = RoomState::default();
        room.header.id = 101;
        room.header.title = "Worktree polish".into();
        room.header.cwd = "/home/tanner/worktrees/feat-polish".into();
        room.agent.cwd = "/home/tanner/worktrees/feat-polish".into();
        room.header.worktree = Some(SessionWorktree {
            path: Some("/home/tanner/worktrees/feat-polish".into()),
            branch: "feat/worktree-polish".into(),
            source: "/home/tanner/dev/pi-pocket".into(),
        });
        st.app.rooms.insert(101, room);
        st.open_overlay(Overlay::Worktree);
        (st, rx)
    }

    #[test]
    fn b111b_worktree_sheet_remove_and_change_folder_have_button_roles() {
        let (st, mut rx) = worktree_state();
        let mut rt = run(st, (1000.0, 720.0));
        assert_no_horizontal_overflow(&rt, "worktree-info", "worktree sheet at 1000x720");

        let els = rt.elements();
        let remove_btn = els.iter().find(|e| {
            !e.exiting
                && e.role == "button"
                && e.accessible_name
                    .as_deref()
                    .or(e.label.as_deref())
                    .is_some_and(|n| n.contains("Remove"))
        });
        assert!(
            remove_btn.is_some(),
            "expected a button-role Remove control in the worktree sheet"
        );

        let change_btn = els.iter().find(|e| {
            !e.exiting
                && e.role == "button"
                && e.accessible_name
                    .as_deref()
                    .or(e.label.as_deref())
                    .is_some_and(|n| n == "Change folder…")
        });
        assert!(
            change_btn.is_some(),
            "expected a button-role 'Change folder…' control in the worktree sheet"
        );

        // Clicking Remove dispatches RemoveWorktree { force: false }.
        let remove_key = remove_btn.unwrap().key.clone().expect("remove key");
        rt.try_click(&remove_key).expect("click remove button");
        rt.frame(2.5);
        let cmd = rx.try_recv().expect("expected RemoveWorktree command");
        assert!(
            matches!(
                cmd,
                BackendCommand::App(AppAction::RemoveWorktree {
                    id: 101,
                    force: false
                })
            ),
            "expected RemoveWorktree {{ force: false }}, got {cmd:?}"
        );

        // 409 uncommitted changes shows "Remove anyway" button and clicking it forces removal.
        rt.state
            .apply_backend_event(BackendEvent::WorktreeRemoveDirty { conv_id: 101 });
        rt.invalidate();
        rt.frame(3.0);
        assert_no_horizontal_overflow(&rt, "worktree-info", "worktree dirty confirm");
        let force_btn = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.role == "button"
                    && e.accessible_name
                        .as_deref()
                        .or(e.label.as_deref())
                        .is_some_and(|n| n == "Remove anyway")
            })
            .expect("expected 'Remove anyway' button after 409 dirty");
        let force_key = force_btn.key.expect("force remove key");
        rt.try_click(&force_key).expect("click Remove anyway");
        rt.frame(3.5);
        let force_cmd = rx.try_recv().expect("expected force RemoveWorktree");
        assert!(
            matches!(
                force_cmd,
                BackendCommand::App(AppAction::RemoveWorktree {
                    id: 101,
                    force: true
                })
            ),
            "expected RemoveWorktree {{ force: true }}, got {force_cmd:?}"
        );

        // Clicking Change folder… opens folder picker in change mode and choosing a folder sends Configure.
        let change_key = change_btn.unwrap().key.clone().expect("change key");
        rt.try_click(&change_key).expect("click Change folder…");
        rt.frame(4.0);
        assert_eq!(rt.state.change_folder_session, Some(101));
        let browse_cmd = rx.try_recv().expect("expected BrowseFs on change folder open");
        assert!(matches!(
            browse_cmd,
            BackendCommand::App(AppAction::BrowseFs { .. })
        ));
        rt.state.app.fs_browse = Some(FsBrowseResponse {
            path: "/home/tanner/dev".into(),
            parent: Some("/home/tanner".into()),
            home: "/home/tanner".into(),
            dirs: vec![FsDir {
                name: "other-project".into(),
                path: "/home/tanner/dev/other-project".into(),
            }],
            recent: Vec::new(),
        });
        rt.invalidate();
        rt.frame(4.5);
        assert_no_horizontal_overflow(&rt, "change-folder", "change folder modal");

        rt.try_click("fs-dir-open-/home/tanner/dev/other-project")
            .expect("pick directory in change folder mode");
        rt.frame(5.0);
        let _ = rx.try_recv(); // BrowseFs for picked folder
        rt.try_click("change-folder-submit")
            .expect("confirm Change folder");
        rt.frame(5.5);
        let cfg_cmd = rx.try_recv().expect("expected Configure cwd command");
        assert!(
            matches!(
                cfg_cmd,
                BackendCommand::App(AppAction::Configure {
                    id: 101,
                    model: None,
                    thinking_level: None,
                    cwd: Some(ref p),
                }) if p == "/home/tanner/dev/other-project"
            ),
            "expected Configure {{ cwd: Some(\"/home/tanner/dev/other-project\") }}, got {cfg_cmd:?}"
        );
        assert_eq!(rt.state.overlay, None);
        assert_eq!(rt.state.change_folder_session, None);
    }

    #[test]
    fn b111b_worktree_sheet_800x600_long_text_released_and_standard_checkout() {
        let long_branch = format!("feat/{}", "very-long-unbroken-branch-segment-".repeat(4));
        let long_path = format!(
            "/mnt/games/Development/{}/workspace",
            "extremely-long-unbroken-folder-name".repeat(3)
        );
        let (mut st, _rx) = worktree_state();
        {
            let room = st.app.rooms.get_mut(&101).unwrap();
            room.header.cwd = long_path.clone();
            room.agent.cwd = long_path.clone();
            room.header.worktree = Some(SessionWorktree {
                path: Some(long_path.clone()),
                branch: long_branch,
                source: long_path.clone(),
            });
        }
        let mut rt = run(st, (800.0, 600.0));
        assert_no_horizontal_overflow(
            &rt,
            "worktree-info",
            "worktree sheet with long server strings at 800x600",
        );

        // Open change-folder mode at 800x600: submit must be disabled while path equals current cwd.
        rt.try_click("wt-change-folder-btn")
            .expect("open change folder");
        rt.frame(2.5);
        assert_no_horizontal_overflow(&rt, "change-folder", "change folder at 800x600");
        let submit = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("change-folder-submit"))
            .expect("change-folder-submit button");
        assert_eq!(submit.role, "button");
        assert!(
            submit.disabled,
            "Change folder submit must be disabled when selected folder equals current cwd"
        );

        // Released worktree hides Remove and Change folder…
        rt.state.change_folder_session = None;
        rt.state.app.rooms.get_mut(&101).unwrap().header.worktree_released =
            Some(pp_protocol::types::WorktreeReleased {
                branch: "feat/released".into(),
                source: Some("/repo".into()),
                at: 1000,
                state: "released".into(),
            });
        rt.invalidate();
        rt.frame(3.0);
        assert_no_horizontal_overflow(&rt, "worktree-info", "released worktree at 800x600");
        let els = rt.elements();
        assert!(
            !els.iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("wt-remove-btn")),
            "released worktree must not show Remove button"
        );
        assert!(
            !els.iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("wt-change-folder-btn")),
            "released worktree must not show Change folder button"
        );

        // Standard checkout (no worktree, not released) shows Change folder… and no Remove.
        let room = rt.state.app.rooms.get_mut(&101).unwrap();
        room.header.worktree_released = None;
        room.header.worktree = None;
        rt.invalidate();
        rt.frame(3.5);
        assert_no_horizontal_overflow(&rt, "worktree-info", "standard checkout at 800x600");
        let els = rt.elements();
        assert!(
            !els.iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("wt-remove-btn")),
            "standard checkout must not show Remove button"
        );
        assert!(
            els.iter().any(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("wt-change-folder-btn")
                    && e.role == "button"
            }),
            "standard checkout must show Change folder… button with role button"
        );
    }

    fn a11y19_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn a11y19_has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: rune::Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && a11y19_color_close(*color, ring_color)
            )
        })
    }

    fn a11y19_press_key(rt: &mut Runtime<DesktopState>, key: rune::Key, clock: &mut f64) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn a11y19_tab_to(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
        ring_color: rune::Color,
    ) {
        let mut reached = false;
        for _ in 0..48 {
            a11y19_press_key(rt, rune::Key::Tab, clock);
            if rt.presented_focus_key() == Some(target_key) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-301: Tab must reach `{target_key}`; last focused = {:?}",
            rt.presented_focus_key()
        );
        *clock += 0.25;
        assert!(
            a11y19_has_kit_focus_ring(rt, *clock, ring_color),
            "X-301: focused `{target_key}` must paint the kit focus ring"
        );
    }

    fn a11y19_assert_button(rt: &Runtime<DesktopState>, key: &str, expected_prefix: &str) {
        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-301: missing live element `{key}`"));
        assert_eq!(el.role, "button", "X-301: `{key}` must expose role button");
        assert!(el.focusable, "X-301: `{key}` must be a Tab stop");
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "X-301: `{key}` hit target must be >= 24x24 pt, got {}x{}",
            el.target[2],
            el.target[3]
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            name.starts_with(expected_prefix),
            "X-301: `{key}` name {name:?} must start with {expected_prefix:?}"
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some(key)
                    && matches!(
                        i.rule,
                        rune::A11yAuditRule::UnnamedControl
                            | rune::A11yAuditRule::LabelInNameMismatch
                            | rune::A11yAuditRule::SmallTarget
                            | rune::A11yAuditRule::FocusRoleMismatch
                            | rune::A11yAuditRule::UnnamedImage
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-301: `{key}` must have zero a11y audit issues, got: {bad:#?}"
        );
    }

    #[inline(never)]
    fn a11y19_check_worktree_close_with(close_key: rune::Key) {
        let (mut st, _rx) = worktree_state();
        st.worktree_remove_dirty = Some(101);
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, (1000.0, 720.0));
        let mut clock = 2.0;

        a11y19_assert_button(&rt, "modal-close-Worktree Info", "Close");
        a11y19_tab_to(&mut rt, "modal-close-Worktree Info", &mut clock, ring_color);
        a11y19_press_key(&mut rt, close_key.clone(), &mut clock);
        assert_eq!(
            rt.state.overlay, None,
            "X-301: {close_key:?} on `modal-close-Worktree Info` must close Worktree Info"
        );
        assert_eq!(
            rt.state.worktree_remove_dirty, None,
            "X-301: closing Worktree Info must clear worktree_remove_dirty"
        );
    }

    #[test]
    fn a11y19_x301_worktree_info_close_and_refresh() {
        let (st, mut rx) = worktree_state();
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, (1000.0, 720.0));
        let mut clock = 2.0;
        while rx.try_recv().is_ok() {}

        a11y19_assert_button(&rt, "wt-refresh-preview", "Refresh preview");
        a11y19_assert_button(&rt, "modal-close-Worktree Info", "Close");
        a11y19_assert_button(&rt, "wt-copy-path", "Copy path");
        a11y19_assert_button(&rt, "wt-remove-btn", "Remove the worktree");
        a11y19_assert_button(&rt, "wt-change-folder-btn", "Change folder…");

        // Tab to Refresh preview, verify kit focus ring, activate with Return and Space.
        a11y19_tab_to(&mut rt, "wt-refresh-preview", &mut clock, ring_color);
        a11y19_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert!(
            matches!(
                rx.try_recv(),
                Ok(BackendCommand::LoadWorktreePreview {
                    conv_id: Some(101),
                    cwd: None
                })
            ),
            "X-301: Return on `wt-refresh-preview` must dispatch LoadWorktreePreview"
        );
        a11y19_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert!(
            matches!(
                rx.try_recv(),
                Ok(BackendCommand::LoadWorktreePreview {
                    conv_id: Some(101),
                    cwd: None
                })
            ),
            "X-301: Space on `wt-refresh-preview` must dispatch LoadWorktreePreview"
        );
        drop(rt);

        a11y19_check_worktree_close_with(rune::Key::Enter);
        a11y19_check_worktree_close_with(rune::Key::Text(" ".into()));
    }
}

