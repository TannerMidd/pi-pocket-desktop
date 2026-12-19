pub(crate) mod folder_picker;
mod worktree;

use pp_state::AppAction;
use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::worker::BackendCommand;

use super::KEY_NEW_FOLDER;
use super::widgets::{push_modal, modal_header_with_icon, close_active_modal, secondary_button};
use self::folder_picker::{append_folder_picker_sections, resolve_typed_path};
use self::worktree::{
    append_worktree_section, effective_cwd, request_worktree_preview, worktree_preview_ready,
};

// ---------------------------------------------------------------------------
// New Session Modal
// ---------------------------------------------------------------------------

pub(crate) fn push_new_session(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let header = modal_header_with_icon(
        &icons::FOLDER,
        "New Session",
        Some("Choose a workspace folder or isolate work in a git worktree."),
        k,
        t,
        close_active_modal,
    );

    let title_field = col()
        .w_full()
        .gap(4.0)
        .child(
            text("Title (optional)")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(
            TextInput::new(&s.new_session_title_edit)
                .placeholder("e.g. Refactor diff renderer…")
                .width(None)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.new_session_title_edit)
                .build(k),
        );

    let current_cwd = effective_cwd(s);
    let current_is_fav = !current_cwd.is_empty()
        && s.app
            .folder_favorites
            .iter()
            .any(|f| f == &current_cwd);
    let cwd_for_star = current_cwd.clone();

    let cwd_input = TextInput::new(&s.new_session_cwd_edit)
        .placeholder("/path/to/workspace")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.new_session_cwd_edit)
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            st.app.new_session_cwd = st.new_session_cwd_edit.text.clone();
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            let raw = st.new_session_cwd_edit.text.trim().to_string();
            if !raw.is_empty() {
                let p = resolve_typed_path(st, &raw);
                st.app.new_session_cwd = p.clone();
                st.new_session_cwd_edit.replace_text(&p);
                st.dispatch(AppAction::BrowseFs {
                    path: Some(p.clone()),
                    hidden: false,
                });
                if st.app.new_session_worktree {
                    request_worktree_preview(st, &p);
                }
            }
        })
        .build(k);

    // X-201: named keyboard button with kit focus ring for starring/unstarring the workspace path.
    let star_label = if current_is_fav {
        "Unstar this folder"
    } else {
        "Star this folder"
    };
    let star_cwd_btn = sheet_button(
        row()
            .key("new-session-star-cwd")
            .size(30.0, 30.0)
            .center()
            .radius(t.r_control)
            .fill(t.card)
            .border(
                1.0,
                if current_is_fav {
                    t.warn.alpha(0.55)
                } else {
                    t.hair_strong
                },
            )
            .hover_fill(k.c.hover)
            .help(star_label)
            .child(
                icons::svg(
                    &icons::STAR,
                    14.0,
                    if current_is_fav { t.warn } else { t.muted },
                )
                .a11y_hidden(),
            ),
        star_label,
        false,
        k,
        move |st: &mut DesktopState| {
            let p = if cwd_for_star.is_empty() {
                effective_cwd(st)
            } else {
                cwd_for_star.clone()
            };
            if p.is_empty() {
                return;
            }
            let starred = !st.app.folder_favorites.iter().any(|f| f == &p);
            if starred {
                st.app.folder_favorites.push(p.clone());
            } else {
                st.app.folder_favorites.retain(|f| f != &p);
            }
            st.send_command(BackendCommand::SetFolderFavorite { path: p, starred });
        },
    );

    let browse_btn = secondary_button("Browse", k, t, |st: &mut DesktopState| {
        let raw = effective_cwd(st);
        let p = resolve_typed_path(st, &raw);
        if !raw.is_empty() {
            st.app.new_session_cwd = p.clone();
            st.new_session_cwd_edit.replace_text(&p);
        }
        st.dispatch(AppAction::BrowseFs {
            path: (!p.is_empty()).then_some(p.clone()),
            hidden: false,
        });
        if st.app.new_session_worktree && !p.is_empty() {
            request_worktree_preview(st, &p);
        }
    });

    let cwd_field = col()
        .w_full()
        .gap(4.0)
        .child(
            text("Workspace path")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(el().grow(1.0).min_w(0.0).child(cwd_input))
                .child(star_cwd_btn)
                .child(browse_btn),
        );

    let mut form_body = col()
        .w_full()
        .padding(14.0)
        .gap(10.0)
        .child(title_field)
        .child(cwd_field);

    form_body = append_folder_picker_sections(form_body, s, &current_cwd, k, t);
    form_body = append_worktree_section(form_body, s, &current_cwd, k, t);

    let worktree_blocked = s.app.new_session_worktree && !worktree_preview_ready(s, &current_cwd);
    let mut start_body = row()
        .key("new-session-start-btn")
        .px(12.0)
        .py(6.0)
        .min_w(24.0)
        .min_h(24.0)
        .items_center()
        .radius(t.r_control);

    if worktree_blocked {
        start_body = start_body
            .cursor(Cursor::NotAllowed)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(
                text("Create Session")
                    .font(k.ty.small_medium)
                    .color(t.muted),
            );
    } else {
        start_body = start_body
            .fill(t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .child(
                text("Create Session")
                    .font(k.ty.small_medium)
                    .color(t.brand_fill_ink),
            );
    }

    let start_btn = sheet_button(
        start_body,
        "Create Session",
        worktree_blocked,
        k,
        |st: &mut DesktopState| {
            let raw = effective_cwd(st);
            let cwd = resolve_typed_path(st, &raw);
            if cwd.is_empty() {
                st.app
                    .push_notice("warning", "Choose a workspace directory first");
                return;
            }
            let worktree = st.app.new_session_worktree;
            if worktree && !worktree_preview_ready(st, &cwd) {
                return;
            }
            let raw_title = st.new_session_title_edit.text.trim().to_string();
            let title = (!raw_title.is_empty()).then_some(raw_title);
            st.dispatch(AppAction::CreateSession {
                cwd,
                title,
                worktree,
            });
            st.app.active_modal = None;
            st.surface_text_edits.remove(KEY_NEW_FOLDER);
        },
    );

    let footer = row()
        .key("new-session-footer")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .items_center()
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            secondary_button("Cancel", k, t, close_active_modal).key("new-session-cancel-btn"),
        )
        .child(start_btn);

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("new-session-scroll")
                .w_full()
                .max_h(560.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(form_body)
                .pocket_scroll_bar(k),
        )
        .child(footer);

    push_modal(
        overlays,
        "new-session",
        580.0,
        680.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{FsBrowseResponse, FsDir, ServerEvent, WorktreePreview};
    use pp_state::{ActiveModal, apply_server_event};
    use rune::{Env, Runtime};
    use serde_json::json;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

    fn new_session_state(cwd: &str, with_browse: bool, worktree_on: bool) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.active_modal = Some(ActiveModal::NewSession);
        st.app.new_session_cwd = cwd.to_string();
        st.new_session_cwd_edit.replace_text(cwd);
        st.app.new_session_worktree = worktree_on;
        st.app.folder_favorites = vec![
            "/home/dev/shop-web".to_string(),
            "/home/dev/rune-canvas".to_string(),
        ];
        if with_browse {
            st.app.fs_browse = Some(FsBrowseResponse {
                path: cwd.to_string(),
                parent: Some("/home/dev".to_string()),
                home: "/home/dev".to_string(),
                dirs: vec![
                    FsDir {
                        name: "exports".to_string(),
                        path: format!("{cwd}/exports"),
                    },
                    FsDir {
                        name: "src".to_string(),
                        path: format!("{cwd}/src"),
                    },
                    FsDir {
                        name: "test".to_string(),
                        path: format!("{cwd}/test"),
                    },
                ],
                recent: Vec::new(),
            });
        } else {
            st.app.fs_browse = None;
        }
        st
    }

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn ready_preview(cwd: &str) -> WorktreePreview {
        let mut preview = WorktreePreview {
            ok: true,
            status: "ready".into(),
            path: Some(cwd.into()),
            ..Default::default()
        };
        preview.extra.insert(
            "placement".into(),
            json!({
                "destinationLabel": "Same drive",
                "destinationPath": format!("~/worktrees/{}", cwd.trim_start_matches('/'))
            }),
        );
        preview
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::runtime::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("no element with key `{key}`"))
    }

    #[test]
    fn b111c_new_session_modal_worktree_section_fits_and_scrolls_at_800x600() {
        // 1) At 800x600 with the toggle on and a long unspaced preview path:
        //    the worktree section sits inside the modal scroll area with no horizontal overflow.
        let mut st_compact = new_session_state("/home/dev/shop-web", false, true);
        let mut long_prev = ready_preview("/home/dev/shop-web");
        long_prev.extra.insert(
            "placement".into(),
            json!({
                "destinationLabel": "Same drive",
                "destinationPath": "/home/user/Development/pi-pocket-desktop-polish/worktrees/very-long-unspaced-segment-that-must-wrap-cleanly-inside-modal"
            }),
        );
        apply_server_event(
            &mut st_compact.app,
            ServerEvent::WorktreePreviewLoaded {
                conversation_id: None,
                cwd: None,
                preview: long_prev,
            },
        );
        let rt_compact = run(st_compact, (800.0, 600.0));
        assert!(rt_compact.duplicate_keys().is_empty(), "duplicate keys in compact modal");
        assert_no_horizontal_overflow(&rt_compact, "new-session", "800x600 compact wt=on");
        let panel = rect_of(&rt_compact, "new-session-panel");
        let scroll = rect_of(&rt_compact, "new-session-scroll");
        let footer = rect_of(&rt_compact, "new-session-footer");
        let toggle = rect_of(&rt_compact, "new-session-worktree-toggle");
        let preview = rect_of(&rt_compact, "new-session-wt-preview");
        assert!(
            scroll[1] + scroll[3] <= footer[1] + 1.0
                && footer[1] + footer[3] <= panel[1] + panel[3] + 1.0,
            "scroll/footer must fit inside panel at 800x600: panel={panel:?} scroll={scroll:?} footer={footer:?}"
        );
        assert!(
            toggle[1] >= scroll[1] - 1.0 && toggle[1] + toggle[3] <= scroll[1] + scroll[3] + 1.0,
            "worktree toggle must be inside scroll area at 800x600: toggle={toggle:?} scroll={scroll:?}"
        );
        assert!(
            preview[1] >= scroll[1] - 1.0
                && preview[1] + preview[3] <= scroll[1] + scroll[3] + 1.0,
            "worktree preview must be inside scroll area at 800x600: preview={preview:?} scroll={scroll:?}"
        );

        // 2) At 800x600 with the directory browser open + favorites + worktree toggle on:
        //    the modal body scrolls cleanly so the worktree section is reachable inside the scroll area.
        let mut st_browse = new_session_state("/home/dev/shop-web", true, true);
        apply_server_event(
            &mut st_browse.app,
            ServerEvent::WorktreePreviewLoaded {
                conversation_id: None,
                cwd: None,
                preview: ready_preview("/home/dev/shop-web"),
            },
        );
        let mut rt_browse = run(st_browse, (800.0, 600.0));
        assert!(rt_browse.duplicate_keys().is_empty(), "duplicate keys in browse modal");
        assert_no_horizontal_overflow(&rt_browse, "new-session", "800x600 browse wt=on");
        let panel = rect_of(&rt_browse, "new-session-panel");
        let scroll = rect_of(&rt_browse, "new-session-scroll");
        let footer = rect_of(&rt_browse, "new-session-footer");
        assert!(
            scroll[1] + scroll[3] <= footer[1] + 1.0
                && footer[1] + footer[3] <= panel[1] + panel[3] + 1.0,
            "scroll/footer must stay inside modal panel at 800x600: panel={panel:?} scroll={scroll:?} footer={footer:?}"
        );
        let (_, max_y) = rt_browse
            .scroll_max_f64("new-session-scroll")
            .expect("new-session-scroll must be a live scroll viewport");
        assert!(
            max_y > 10.0,
            "expected new-session-scroll to scroll at 800x600 with browser open (max_y={max_y:.1})"
        );

        // Scroll to the bottom of the modal body and verify worktree section sits inside scroll viewport.
        let cx = scroll[0] + scroll[2] * 0.5;
        let cy = scroll[1] + scroll[3] * 0.5;
        for _ in 0..8 {
            rt_browse.wheel(cx, cy, -120.0);
            rt_browse.frame(2.5);
        }
        let scrolled_y = rt_browse
            .scroll_offset_f64("new-session-scroll")
            .map_or(0.0, |(_, y)| y);
        assert!(
            scrolled_y > 10.0,
            "wheel must scroll new-session-scroll at 800x600 (scrolled_y={scrolled_y:.1})"
        );
        let toggle = rect_of(&rt_browse, "new-session-worktree-toggle");
        let preview = rect_of(&rt_browse, "new-session-wt-preview");
        assert!(
            toggle[1] >= scroll[1] - 1.0 && toggle[1] + toggle[3] <= scroll[1] + scroll[3] + 1.0,
            "scrolled toggle must sit inside scroll area: toggle={toggle:?} scroll={scroll:?}"
        );
        assert!(
            preview[1] >= scroll[1] - 1.0
                && preview[1] + preview[3] <= scroll[1] + scroll[3] + 1.0,
            "scrolled preview must sit inside scroll area: preview={preview:?} scroll={scroll:?}"
        );

        // 3) At 1280x800 (the LIVE-01 repro) with browser + favorites + worktree toggle on:
        //    the entire worktree section fits cleanly inside the modal without clipping.
        let mut st_1280 = new_session_state("/home/dev/shop-web", true, true);
        apply_server_event(
            &mut st_1280.app,
            ServerEvent::WorktreePreviewLoaded {
                conversation_id: None,
                cwd: None,
                preview: ready_preview("/home/dev/shop-web"),
            },
        );
        let rt_1280 = run(st_1280, (1280.0, 800.0));
        assert!(rt_1280.duplicate_keys().is_empty(), "duplicate keys at 1280x800");
        assert_no_horizontal_overflow(&rt_1280, "new-session", "1280x800 browse wt=on");
        let panel_1280 = rect_of(&rt_1280, "new-session-panel");
        let scroll_1280 = rect_of(&rt_1280, "new-session-scroll");
        let toggle_1280 = rect_of(&rt_1280, "new-session-worktree-toggle");
        let preview_1280 = rect_of(&rt_1280, "new-session-wt-preview");
        assert!(
            toggle_1280[1] + toggle_1280[3] <= scroll_1280[1] + scroll_1280[3] + 1.0
                && scroll_1280[1] + scroll_1280[3] <= panel_1280[1] + panel_1280[3] + 1.0,
            "1280x800 toggle must not clip: toggle={toggle_1280:?} scroll={scroll_1280:?} panel={panel_1280:?}"
        );
        assert!(
            preview_1280[1] + preview_1280[3] <= scroll_1280[1] + scroll_1280[3] + 1.0,
            "1280x800 preview must not clip: preview={preview_1280:?} scroll={scroll_1280:?}"
        );
    }

    #[test]
    fn b111c_start_disabled_until_folder_worktree_preview_is_ready() {
        // Toggle off -> Start is enabled.
        let rt_off = run(new_session_state("/home/dev/new-proj", false, false), (800.0, 600.0));
        assert!(
            !find_el(&rt_off, "new-session-start-btn").disabled,
            "Start must be enabled when worktree toggle is off"
        );

        // Toggle on, no preview yet -> Start is disabled and pressing it does not close the modal.
        let mut rt = run(new_session_state("/home/dev/new-proj", false, true), (800.0, 600.0));
        let start = find_el(&rt, "new-session-start-btn");
        assert!(
            start.disabled,
            "Start must be disabled while worktree preview for chosen folder is not loaded"
        );
        let _ = rt.try_click("new-session-start-btn");
        rt.frame(2.5);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::NewSession),
            "clicking disabled Start must not submit or close the New Session modal"
        );

        // Preview loaded for a DIFFERENT folder -> Start stays disabled for /home/dev/new-proj.
        rt.update(|st, _| {
            apply_server_event(
                &mut st.app,
                ServerEvent::WorktreePreviewLoaded {
                    conversation_id: None,
                    cwd: None,
                    preview: ready_preview("/home/dev/other-proj"),
                },
            );
        });
        rt.frame(3.0);
        assert!(
            find_el(&rt, "new-session-start-btn").disabled,
            "preview for another folder must not enable Start for /home/dev/new-proj"
        );

        // Blocked preview for /home/dev/new-proj -> Start stays disabled.
        rt.update(|st, _| {
            apply_server_event(
                &mut st.app,
                ServerEvent::WorktreePreviewLoaded {
                    conversation_id: None,
                    cwd: None,
                    preview: WorktreePreview {
                        ok: false,
                        status: "blocked".into(),
                        reason: Some("Not a git repository.".into()),
                        path: Some("/home/dev/new-proj".into()),
                        ..Default::default()
                    },
                },
            );
        });
        rt.frame(3.5);
        assert!(
            find_el(&rt, "new-session-start-btn").disabled,
            "blocked preview must keep Start disabled"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting
                    && e.text
                        .as_deref()
                        .is_some_and(|t| t.contains("Not a git repository."))),
            "blocked preview reason must be rendered in the modal"
        );

        // Ready preview for /home/dev/new-proj (conversation_id: None) -> Start becomes enabled!
        rt.update(|st, _| {
            apply_server_event(
                &mut st.app,
                ServerEvent::WorktreePreviewLoaded {
                    conversation_id: None,
                    cwd: None,
                    preview: ready_preview("/home/dev/new-proj"),
                },
            );
        });
        rt.frame(4.0);
        assert!(
            !find_el(&rt, "new-session-start-btn").disabled,
            "ready preview for chosen folder must enable Start"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting
                    && e.text
                        .as_deref()
                        .is_some_and(|t| t.contains("Destination: Same drive"))),
            "ready preview destination label must be rendered in the modal"
        );

        // Switching to another folder without a preview disables Start again.
        rt.update(|st, _| {
            st.app.new_session_cwd = "/home/dev/third-proj".into();
            st.new_session_cwd_edit
                .replace_text("/home/dev/third-proj");
        });
        rt.frame(4.5);
        assert!(
            find_el(&rt, "new-session-start-btn").disabled,
            "switching to a folder without a ready preview must disable Start again"
        );

        // Switching back to /home/dev/new-proj re-enables Start immediately from cached folder preview.
        rt.update(|st, _| {
            st.app.new_session_cwd = "/home/dev/new-proj".into();
            st.new_session_cwd_edit.replace_text("/home/dev/new-proj");
        });
        rt.frame(5.0);
        assert!(
            !find_el(&rt, "new-session-start-btn").disabled,
            "cached ready preview for /home/dev/new-proj must re-enable Start"
        );
        rt.click("new-session-start-btn");
        rt.frame(5.5);
        assert_eq!(
            rt.state.app.active_modal, None,
            "clicking enabled Start with ready preview must submit and close the modal"
        );
    }

    fn x279_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn x279_has_kit_focus_ring(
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
                    && x279_color_close(*color, ring_color)
            )
        })
    }

    #[inline(never)]
    fn x279_check_enabled_start_keyboard(press_key: rune::Key, label: &str) {
        let mut st = new_session_state("/home/dev/shop-web", false, false);
        st.new_session_title_edit.replace_text("Keyboard Start Test");
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, (1280.0, 800.0));

        let audit = rt.a11y_audit();

        let start = find_el(&rt, "new-session-start-btn");
        assert_eq!(
            start.role, "button",
            "X-279 ({label}): new-session-start-btn must expose role button"
        );
        assert!(
            start.focusable,
            "X-279 ({label}): new-session-start-btn must be a Tab stop (focusable=true)"
        );
        let name = start.accessible_name.or(start.label).unwrap_or_default();
        assert!(
            name.starts_with("Create Session"),
            "X-279 ({label}): accessible name {name:?} must start with visible text \"Create Session\""
        );
        assert!(
            start.rect[2] >= 24.0 && start.rect[3] >= 24.0,
            "X-279 ({label}): new-session-start-btn must be >= 24x24 pt, got {:.1}x{:.1}",
            start.rect[2],
            start.rect[3]
        );
        let start_issues: Vec<_> = audit
            .iter()
            .filter(|i| i.key.as_deref() == Some("new-session-start-btn"))
            .collect();
        assert!(
            start_issues.is_empty(),
            "X-279 ({label}): new-session-start-btn must have zero a11y_audit issues, got {start_issues:#?}"
        );

        let mut clock = 2.0;
        let mut reached = false;
        for _ in 0..40 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("new-session-start-btn") {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-279 ({label}): Tab must reach new-session-start-btn; last focus={:?}",
            rt.presented_focus_key()
        );
        clock += 0.05;
        assert!(
            x279_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-279 ({label}): focused new-session-start-btn must paint the kit focus ring"
        );

        rt.key(rune::KeyEvent {
            key: press_key,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.active_modal, None,
            "X-279 ({label}): pressing {label} on Start must submit and close New Session modal"
        );
        let created = rt
            .state
            .app
            .sessions
            .first()
            .expect("X-279: session list must contain created session");
        assert_eq!(
            created.cwd, "/home/dev/shop-web",
            "X-279 ({label}): created session must use chosen cwd"
        );
        assert_eq!(
            created.title.as_deref(),
            Some("Keyboard Start Test"),
            "X-279 ({label}): created session must keep entered title"
        );
    }

    #[inline(never)]
    fn x279_check_disabled_start_skipped_by_tab() {
        let st = new_session_state("/home/dev/new-proj", false, true);
        let mut rt = run(st, (1280.0, 800.0));
        let start = find_el(&rt, "new-session-start-btn");
        assert_eq!(start.role, "button");
        assert!(start.disabled, "X-279: worktree-blocked Start must be disabled");
        assert!(
            !start.focusable,
            "X-279: disabled Start must not be a Tab stop"
        );
        let start_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("new-session-start-btn"))
            .collect();
        assert!(
            start_issues.is_empty(),
            "X-279: disabled Start must have zero a11y_audit issues, got {start_issues:#?}"
        );
        let mut clock = 2.0;
        for _ in 0..30 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            assert_ne!(
                rt.presented_focus_key(),
                Some("new-session-start-btn"),
                "X-279: Tab must skip disabled Start"
            );
        }
    }

    #[test]
    fn t128_x279_start_is_tab_stop() {
        x279_check_enabled_start_keyboard(rune::Key::Enter, "Return");
        x279_check_enabled_start_keyboard(rune::Key::Text(" ".into()), "Space");
        x279_check_disabled_start_skipped_by_tab();
    }
}

