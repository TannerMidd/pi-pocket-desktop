pub mod account;
pub mod boards;
pub mod composer;
pub mod design;
pub mod home;
pub mod icons;
pub mod inspector;
pub mod markdown;
pub mod overlays;
pub mod overlays_parity;
pub mod rail;
pub mod server_compat;
pub mod sheets_extensions;
pub mod sheets_settings;
pub mod sheets_tools;
pub mod sidebar;
pub mod status_line;
pub mod surfaces;
pub mod topbar;
pub mod transcript;

use rune::{Cursor, Cx, El, col, el, memo, row, text};
use rune_kit::Kit;

use crate::app_state::{ActiveResizeGuide, DesktopState, ResizeKind};
use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};

/// Root view of Pi Pocket Desktop (`AppSpec::view`).
pub fn render_root(s: &DesktopState, cx: &mut Cx<DesktopState>) -> El {
    let k = build_kit_cached_for_state(s);
    crate::theme_kit::apply_view_defaults(cx, &k);
    let t = k.ext::<PocketTokens>().into_owned();
    let theme_key = s.theme_memo_key();

    let mut workspace = row()
        .key("root-workspace")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(8.0)
        .gap(6.0)
        .fill(t.desk);

    // 1 + 2. Unified Left Navigation Window (Places Rail + Resizable Sidebar with zero gap)
    let rail_ver = (
        s.app.sessions_rev,
        s.app.active_session,
        s.app.rail_dest as u8,
        s.app.sidebar_folded,
        s.app.connection.label(),
        s.app.user.name.as_str(),
        s.workspace_board.is_some(),
        theme_key,
    );

    let mut nav_window = row()
        .key("nav-window")
        .h_full()
        .min_h(0.0)
        .fill(t.rail)
        .radius(t.r_window)
        .border(1.0, t.window_border)
        .clip_rounded(t.r_window)
        .child(memo("rail", rail_ver, || rail::render_rail(s, &k)));

    if !s.app.sidebar_folded {
        let sb_width = s.sidebar_pane.width().clamp(220.0, 480.0);
        let sidebar_ver = (
            (
                s.app.sessions_rev,
                s.app.active_session,
                s.app.split_session,
                s.app.rail_dest as u8,
                s.app.sidebar_tab as u8,
                s.app.sidebar_search.as_str(),
                s.sidebar_search_edit.text.as_str(),
            ),
            (
                s.quiet_expanded,
                s.sidebar_limit,
                s.recent_filter_pinned,
                s.app.expanded_families.len(),
                s.app.multi_selected.len(),
                s.app.tag_filter.len(),
                s.app.session_tags.len(),
            ),
            (
                s.app.connection.label(),
                s.app.guard.enabled,
                s.app.guard.ready,
                s.app.guard.available,
                theme_key,
            ),
        );
        nav_window = nav_window.child(
            col()
                .key("sidebar-slot")
                .w(sb_width)
                .h_full()
                .min_h(0.0)
                .child(memo("sidebar-panel", sidebar_ver, || {
                    sidebar::render_sidebar(s, &k)
                })),
        );
    }

    workspace = workspace.child(nav_window);

    if !s.app.sidebar_folded {
        workspace = workspace.child(resize_gutter(
            "sidebar-resize",
            ResizeKind::Sidebar,
            s.active_resize
                .is_some_and(|g| g.kind == ResizeKind::Sidebar),
            t.hair,
            t.brand,
            (220.0, 480.0),
            |s| s.sidebar_pane.width(),
            |s, w| s.sidebar_pane.set_width(w.clamp(220.0, 480.0)),
            1.0,
        ));
    }

    // 3. Center Main Workspace Window
    let main_focused =
        !s.app.inspector.is_open() && s.overlay.is_none() && s.app.active_modal.is_none();
    let main_border = if main_focused {
        t.window_border_active
    } else {
        t.window_border
    };

    let mut main_pane = col()
        .key("main-pane")
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .min_w(320.0)
        .fill(t.pane)
        .radius(t.r_window)
        .border(1.0, main_border)
        .clip_rounded(t.r_window);

    if let Some(banner) = server_compat::render_server_compat_banner(s, &k) {
        main_pane = main_pane.child(banner);
    }

    // Optional horizontal numbered session tabs strip (memoized)
    if s.app.show_session_tabs && !s.app.sessions.is_empty() {
        let tabs_ver = (
            s.app.sessions_rev,
            s.app.active_session,
            s.app.split_session,
            theme_key,
        );
        main_pane = main_pane.child(memo("session-tabs", tabs_ver, || {
            topbar::render_session_tabs(s, &k)
        }));
    }

    if let Some(board) = s.workspace_board.as_ref() {
        main_pane = main_pane.child(boards::render_workspace_board(s, board, &k));
    } else if let Some(room) = s.app.active_room() {
        let rid = room.header.id;
        let sub_busy_count = room
            .subagents
            .iter()
            .filter(|a| a.busy || a.waiting.unwrap_or(false))
            .count();
        let sub_wait_count = room
            .subagents
            .iter()
            .filter(|a| a.waiting.unwrap_or(false))
            .count();
        let sub_fail_count = room
            .subagents
            .iter()
            .filter(|a| a.is_unresolved_failure())
            .count();
        let topbar_ver = (
            (
                rid,
                room.header.kind.as_str(),
                room.header.parent.as_ref().map(|p| p.id),
                room.header.title.as_str(),
                room.live.busy,
                room.approvals.len(),
                room.changes.as_ref().map_or(0, |c| c.files.len()),
                room.viewers.len(),
                room.plan.as_ref().map(|p| p.on),
            ),
            (
                sub_busy_count,
                sub_wait_count,
                sub_fail_count,
                s.app.inspector.is_open(),
                s.app.inspector as u8,
                s.app.split_session,
                s.app.session_tags.get(&rid).map_or(0, Vec::len),
                s.team_bar_open.get(&rid).copied().unwrap_or(false),
                theme_key,
            ),
        );
        let linked_ver = (s.app.sessions_rev, rid, theme_key);
        main_pane = main_pane
            .child(memo(format!("topbar-{rid}"), topbar_ver, || {
                topbar::render_topbar(s, room, &k)
            }))
            .child(memo(format!("linked-sessions-bar-{rid}"), linked_ver, || {
                topbar::render_linked_sessions_bar(s, room, &k)
            }));

        // Primary or Dual-Pane Split Transcript area
        let transcript_area = if let Some(split_room) = s.app.split_room() {
            row()
                .key("split-transcript-row")
                .grow(1.0)
                .w_full()
                .min_h(0.0)
                .child(
                    col()
                        .key("primary-split-col")
                        .grow(1.0)
                        .h_full()
                        .min_h(0.0)
                        .min_w(0.0)
                        .child(transcript::render_transcript_pane(
                            s, room, "primary", false, &k,
                        )),
                )
                .child(
                    el().key("split-divider")
                        .w(1.0)
                        .h_full()
                        .fill(t.hair_strong),
                )
                .child(
                    col()
                        .key("secondary-split-col")
                        .grow(1.0)
                        .h_full()
                        .min_h(0.0)
                        .min_w(0.0)
                        .child(transcript::render_transcript_pane(
                            s, split_room, "split", true, &k,
                        )),
                )
        } else {
            col()
                .key("single-transcript-col")
                .grow(1.0)
                .w_full()
                .min_h(0.0)
                .child(transcript::render_transcript_pane(
                    s, room, "primary", false, &k,
                ))
        };

        let mut sub_done_count = 0usize;
        let mut sub_stopped_count = 0usize;
        let mut sub_hidden_count = 0usize;
        let mut sub_latest_answered_at = 0u64;
        for a in &room.subagents {
            if a.hidden {
                sub_hidden_count += 1;
            }
            match a.derived_state() {
                "stopped" | "aborted" => sub_stopped_count += 1,
                "done" => sub_done_count += 1,
                _ => {}
            }
            if let Some(ts) = a.answered_at {
                sub_latest_answered_at = sub_latest_answered_at.max(ts);
            }
        }
        let sub_first_answered_at = room.subagents.first().and_then(|a| a.answered_at);

        let team_bar_ver = (
            (
                s.app.sessions_rev,
                rid,
                room.subagents.len(),
                sub_busy_count,
                sub_wait_count,
                sub_fail_count,
                sub_done_count,
                sub_stopped_count,
                sub_hidden_count,
            ),
            (
                sub_first_answered_at,
                sub_latest_answered_at,
                room.approvals.len(),
                room.subagents_held,
                room.linked_reports_held,
                s.app.column_width as u8,
            ),
            (
                s.team_bar_open.get(&rid).copied(),
                s.team_bar_show_finished.get(&rid).copied().unwrap_or(false),
                s.team_bar_stop_confirm,
                s.app.work_cleared_at.get(&rid).copied().unwrap_or(0),
                theme_key,
            ),
        );

        main_pane = main_pane
            .child(transcript_area)
            .child(memo(format!("team-bar-wrap-{rid}"), team_bar_ver, || {
                boards::render_team_bar(s, room, &k)
            }))
            .child(composer::render_composer(s, room, &k));
    } else {
        main_pane = main_pane.child(home::render_home(s, &k));
    }

    let active_room_ref = s.app.active_room();
    let status_room_sig = active_room_ref.map(|r| {
        (
            (
                r.header.id,
                r.stats.context_tokens.unwrap_or(0),
                r.stats.ttft_ms.unwrap_or(0),
                r.stats.tokens_per_sec.map_or(0, |v| (v * 10.0) as u64),
                r.stats.cache_rate.map_or(0, |v| (v * 100.0) as u64),
                (r.header.spend.spent * 100.0) as u64,
            ),
            (
                r.background.len(),
                r.agy_runs.len(),
                r.ask_someone_questions.len(),
                r.schedules.len(),
                r.viewers.len(),
            ),
        )
    });
    let status_ver = (
        (
            s.app.connection.label(),
            s.app.sessions_rev,
            s.app.guard.enabled,
            s.app.guard.ready,
            s.app.guard.available,
            s.app.usage_snapshot.as_ref().map(|u| u.providers.len()),
        ),
        (status_room_sig, theme_key),
    );
    main_pane = main_pane.child(memo("status-line", status_ver, || {
        status_line::render_status_line(s, active_room_ref, &k)
    }));

    workspace = workspace.child(main_pane);

    // 4. Right Docked Inspector Window (Files / Changes Diff / People / Peeks / Subagents / Design)
    if s.app.inspector.is_open() {
        let insp_max = inspector_max_width(s.app.inspector);
        let insp_width = s.inspector_pane.width().clamp(INSPECTOR_MIN_WIDTH, insp_max);
        let insp_memoizable = matches!(
            s.app.inspector,
            pp_state::InspectorTab::Changes
                | pp_state::InspectorTab::Files
                | pp_state::InspectorTab::Peeks
                | pp_state::InspectorTab::Subagents
                | pp_state::InspectorTab::Running
        );
        let insp_el = if insp_memoizable {
            let insp_room_sig = active_room_ref.map(|r| {
                (
                    r.header.id,
                    r.changes.as_ref().map_or(0, |c| c.files.len()),
                    r.files.len(),
                    r.subagents.len(),
                    r.artifacts.len(),
                    r.selected_diff_path.as_deref(),
                    r.selected_diff_patch.as_ref().map(String::len),
                    r.selected_file_path.as_deref(),
                    r.selected_file_view
                        .as_ref()
                        .map(|f| (f.path.as_str(), f.size)),
                )
            });
            let insp_ver = (
                (
                    s.app.inspector as u8,
                    s.app.sessions_rev,
                    s.app.diff_split,
                    s.diff_wrap,
                    s.diff_selected_idx,
                    s.app.viewed_diffs.len(),
                    s.app.peeks.len(),
                    s.app.subagents_board.len(),
                    s.decoded_images.len(),
                ),
                (
                    insp_room_sig,
                    s.file_filter_edit.text.as_str(),
                    theme_key,
                ),
            );
            memo("inspector-window", insp_ver, || {
                inspector::render_inspector(s, &k)
            })
        } else {
            inspector::render_inspector(s, &k)
        };
        workspace = workspace
            .child(resize_gutter(
                "inspector-resize",
                ResizeKind::Inspector,
                s.active_resize
                    .is_some_and(|g| g.kind == ResizeKind::Inspector),
                t.hair,
                t.brand,
                (INSPECTOR_MIN_WIDTH, insp_max),
                |s| s.inspector_pane.width(),
                |s, w| {
                    let max_w = inspector_max_width(s.app.inspector);
                    s.inspector_pane
                        .set_width(w.clamp(INSPECTOR_MIN_WIDTH, max_w));
                },
                -1.0,
            ))
            .child(
                col()
                    .key("inspector-slot")
                    .w(insp_width)
                    .h_full()
                    .min_h(0.0)
                    .child(insp_el),
            );
    }

    let mut overlay_layer = overlays::render_overlays(s, &k);
    if !s.app.notices.is_empty() || !s.undo_archive_ids.is_empty() {
        overlay_layer.push(topbar::render_notices(s, &k));
    }
    if let Some(guide) = s.active_resize {
        overlay_layer.push(render_resize_guide_overlay(guide, &k, &t));
    }
    rune_kit::root(workspace, overlay_layer)
}

const INSPECTOR_MIN_WIDTH: f32 = 280.0;
const INSPECTOR_MAX_WIDTH: f32 = 760.0;
const DESIGN_INSPECTOR_MAX_WIDTH: f32 = 960.0;

/// Exact horizontal offset of `sidebar-slot` from the left edge of the window:
/// `8.0` root workspace padding + `1.0` `nav-window` border + `64.0` Places rail width.
const SIDEBAR_GUIDE_LEFT_OFFSET: f32 = 8.0 + 1.0 + 64.0;

fn inspector_max_width(tab: pp_state::InspectorTab) -> f32 {
    if tab == pp_state::InspectorTab::Design {
        DESIGN_INSPECTOR_MAX_WIDTH
    } else {
        INSPECTOR_MAX_WIDTH
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_resize_drag_phase(
    s: &mut DesktopState,
    kind: ResizeKind,
    phase: rune::Phase,
    drag_data: &mut f32,
    dx: f32,
    bounds: (f32, f32),
    get_w: fn(&DesktopState) -> f32,
    set_w: fn(&mut DesktopState, f32),
    dir: f32,
) {
    let (min_w, max_w) = bounds;
    match phase {
        rune::Phase::Down => {
            let start_w = get_w(s).clamp(min_w, max_w);
            *drag_data = start_w;
            s.active_resize = Some(ActiveResizeGuide {
                kind,
                start_width: start_w,
                target_width: start_w,
                min_width: min_w,
                max_width: max_w,
            });
        }
        rune::Phase::Move => {
            let target = (*drag_data + dx * dir).clamp(min_w, max_w).round();
            if let Some(guide) = s.active_resize.as_mut() {
                guide.target_width = target;
            } else {
                s.active_resize = Some(ActiveResizeGuide {
                    kind,
                    start_width: *drag_data,
                    target_width: target,
                    min_width: min_w,
                    max_width: max_w,
                });
            }
        }
        rune::Phase::Up => {
            let target = s
                .active_resize
                .map(|g| g.target_width)
                .unwrap_or_else(|| (*drag_data + dx * dir).clamp(min_w, max_w))
                .clamp(min_w, max_w)
                .round();
            s.active_resize = None;
            set_w(s, target);
            s.save_prefs();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resize_gutter(
    key: &'static str,
    kind: ResizeKind,
    active: bool,
    idle_color: rune::Color,
    hover_color: rune::Color,
    bounds: (f32, f32),
    get_w: fn(&DesktopState) -> f32,
    set_w: fn(&mut DesktopState, f32),
    dir: f32,
) -> El {
    let base_fill = if active {
        hover_color.alpha(0.75)
    } else {
        idle_color.alpha(0.0)
    };
    let hover_fill = if active {
        hover_color.alpha(0.75)
    } else {
        hover_color.alpha(0.55)
    };
    el().key(key)
        .w(4.0)
        .h_full()
        .radius(2.0)
        .fill(base_fill)
        .hover_fill(hover_fill)
        .cursor(Cursor::ResizeColumn)
        .on_drag(move |s: &mut DesktopState, drag, _tx| {
            apply_resize_drag_phase(
                s,
                kind,
                drag.phase,
                &mut drag.data,
                drag.dx,
                bounds,
                get_w,
                set_w,
                dir,
            );
        })
}

/// Lightweight GPU-composited resize guide overlay rendered during active gutter drag.
/// Intentionally has no pointer handlers or `.hit()` so dragging remains uninterrupted
/// while workspace panes stay completely un-relayouted at 240fps.
fn render_resize_guide_overlay(guide: ActiveResizeGuide, k: &Kit, t: &PocketTokens) -> El {
    let pill = el()
        .key("resize-guide-pill")
        .px(8.0)
        .py(3.0)
        .radius(t.r_pill)
        .fill(t.card_raised)
        .border(1.0, t.brand.alpha(0.35))
        .child(
            text(format!("{} px", guide.target_width as i32))
                .font(k.ty.small_medium.mono())
                .color(t.brand),
        );

    let accent_line = el().w(2.0).h_full().radius(1.0).fill(t.brand);

    match guide.kind {
        ResizeKind::Inspector => row()
            .key("resize-guide-overlay")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .pr(8.0)
            .py(8.0)
            .a11y_hidden()
            .child(el().grow(1.0))
            .child(accent_line)
            .child(
                col()
                    .w(guide.target_width)
                    .h_full()
                    .radius(t.r_window)
                    .fill(t.brand.alpha(0.045))
                    .border(1.0, t.brand.alpha(0.22))
                    .pt(12.0)
                    .pl(10.0)
                    .child(pill),
            ),
        ResizeKind::Sidebar => row()
            .key("resize-guide-overlay")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .pl(SIDEBAR_GUIDE_LEFT_OFFSET)
            .py(8.0)
            .a11y_hidden()
            .child(
                col()
                    .w(guide.target_width)
                    .h_full()
                    .radius(t.r_window)
                    .fill(t.brand.alpha(0.045))
                    .border(1.0, t.brand.alpha(0.22))
                    .pt(12.0)
                    .pr(10.0)
                    .items_end()
                    .child(pill),
            )
            .child(accent_line)
            .child(el().grow(1.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ghost_resize_drag_defers_pane_mutation_until_release() {
        let mut s = DesktopState::new_with_demo(None, None, true);
        s.sidebar_pane.set_width(300.0);
        let bounds = (220.0, 480.0);
        let get_sb = |st: &DesktopState| st.sidebar_pane.width();
        let set_sb = |st: &mut DesktopState, w: f32| st.sidebar_pane.set_width(w.clamp(220.0, 480.0));
        let mut drag_data = 0.0;

        apply_resize_drag_phase(
            &mut s,
            ResizeKind::Sidebar,
            rune::Phase::Down,
            &mut drag_data,
            0.0,
            bounds,
            get_sb,
            set_sb,
            1.0,
        );
        assert_eq!(s.sidebar_pane.width(), 300.0);
        assert_eq!(
            s.active_resize,
            Some(ActiveResizeGuide {
                kind: ResizeKind::Sidebar,
                start_width: 300.0,
                target_width: 300.0,
                min_width: 220.0,
                max_width: 480.0,
            })
        );

        // Moving across multiple positions only updates the ghost guide, never mutating pane width.
        for dx in [24.4, 95.6, 500.0, -45.3] {
            apply_resize_drag_phase(
                &mut s,
                ResizeKind::Sidebar,
                rune::Phase::Move,
                &mut drag_data,
                dx,
                bounds,
                get_sb,
                set_sb,
                1.0,
            );
            assert_eq!(
                s.sidebar_pane.width(),
                300.0,
                "sidebar width must stay frozen during active drag"
            );
        }
        assert_eq!(
            s.active_resize.expect("guide active").target_width,
            255.0,
            "target_width must be clamped and rounded"
        );

        // Release commits exact target width and clears guide.
        apply_resize_drag_phase(
            &mut s,
            ResizeKind::Sidebar,
            rune::Phase::Up,
            &mut drag_data,
            -45.3,
            bounds,
            get_sb,
            set_sb,
            1.0,
        );
        assert_eq!(s.active_resize, None);
        assert_eq!(s.sidebar_pane.width(), 255.0);
    }

    #[test]
    fn ghost_resize_inspector_design_allows_wide_bounds_and_renders() {
        let mut s = DesktopState::new_with_demo(None, None, true);
        s.app.inspector = pp_state::InspectorTab::Design;
        s.inspector_pane.set_width(420.0);

        let max_w = inspector_max_width(s.app.inspector);
        assert_eq!(max_w, 960.0);

        let bounds = (INSPECTOR_MIN_WIDTH, max_w);
        let get_insp = |st: &DesktopState| st.inspector_pane.width();
        let set_insp = |st: &mut DesktopState, w: f32| {
            let max = inspector_max_width(st.app.inspector);
            st.inspector_pane
                .set_width(w.clamp(INSPECTOR_MIN_WIDTH, max));
        };
        let mut drag_data = 0.0;

        apply_resize_drag_phase(
            &mut s,
            ResizeKind::Inspector,
            rune::Phase::Down,
            &mut drag_data,
            0.0,
            bounds,
            get_insp,
            set_insp,
            -1.0,
        );
        // Drag left (-500px * -1.0 = +500px -> 920px, within Design's 960px ceiling)
        apply_resize_drag_phase(
            &mut s,
            ResizeKind::Inspector,
            rune::Phase::Move,
            &mut drag_data,
            -500.0,
            bounds,
            get_insp,
            set_insp,
            -1.0,
        );
        assert_eq!(s.inspector_pane.width(), 420.0);
        assert_eq!(s.active_resize.expect("guide active").target_width, 920.0);

        // Render both inspector and resize guide overlay while Design tab + active resize are open
        let k = build_kit_cached_for_state(&s);
        let t = k.ext::<PocketTokens>().into_owned();
        let _insp_el = inspector::render_inspector(&s, &k);
        let _guide_el = render_resize_guide_overlay(s.active_resize.unwrap(), &k, &t);

        apply_resize_drag_phase(
            &mut s,
            ResizeKind::Inspector,
            rune::Phase::Up,
            &mut drag_data,
            -500.0,
            bounds,
            get_insp,
            set_insp,
            -1.0,
        );
        assert_eq!(s.active_resize, None);
        assert_eq!(s.inspector_pane.width(), 920.0);
    }
}
