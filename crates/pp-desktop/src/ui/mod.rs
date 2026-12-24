#[cfg(test)]
mod a11y_budget_tests;
pub mod account;
pub mod boards;
pub mod composer;
pub mod design;
pub mod home;
pub mod icons;
pub mod inspector;
mod layout_slots;
pub mod markdown;
mod memo_versions;
mod modal;
pub(crate) mod motion;
pub mod overlays;
pub mod overlays_parity;
#[cfg(test)]
mod own1c_tests;
pub(crate) mod pane_focus;
pub mod rail;
pub mod server_compat;
pub mod setup;
pub mod sheets_extensions;
pub mod sheets_relay;
pub mod sheets_sandbox;
pub mod sheets_settings;
pub mod sheets_tools;
pub mod sidebar;
pub mod status_line;
pub mod surfaces;
pub(crate) mod tab_list;
pub mod topbar;
pub mod transcript;
pub mod usage_view;
pub(crate) mod waveform;
pub(crate) mod widget_panes;
pub mod working_mark;
pub(crate) mod workspaces;

use rune::{Cursor, Cx, El, col, el, memo, row, text};
use rune_kit::Kit;

use crate::app_state::{ActiveResizeGuide, DesktopState, ResizeKind};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
use inspector::peeks;

/// The session list's surface. In the dark themes it is level with the chat, and a faint border is
/// between them (web `--step-list: 0%`).
fn sidebar_surface(t: &PocketTokens) -> rune::Color {
    if t.is_light || t.is_lantern {
        t.panel
    } else {
        t.pane
    }
}

/// The rail's surface: a small step under [`sidebar_surface`] (web `--rail`: 6% black).
fn rail_surface(t: &PocketTokens) -> rune::Color {
    if t.is_light || t.is_lantern {
        t.rail
    } else {
        crate::theme_kit::mix(t.pane, rune::Color::BLACK, 0.064)
    }
}

/// The space around the windows (web `--wallpaper` in dark Pocket).
fn desk_surface(t: &PocketTokens) -> rune::Color {
    if t.is_light || t.is_lantern {
        t.desk
    } else {
        crate::theme_kit::mix(t.pane, rune::Color::BLACK, 0.48)
    }
}

/// The row of the sidebar's tabs, and the active tab in it.
fn tab_surfaces(t: &PocketTokens) -> (rune::Color, rune::Color) {
    if t.is_light || t.is_lantern {
        (rail_surface(t), t.card_raised)
    } else {
        (
            crate::theme_kit::mix(t.pane, rune::Color::BLACK, 0.366),
            crate::theme_kit::mix(t.pane, t.body, 0.166),
        )
    }
}

/// `step` over the list in the dark themes; a card where quiet text would not have 4.5:1 on it.
fn lifted(t: &PocketTokens, step: f32) -> rune::Color {
    let fill = crate::theme_kit::mix(t.pane, t.body, step);
    if t.is_light || t.is_lantern || crate::theme_kit::contrast_ratio(t.muted, fill) < 4.5 {
        t.card
    } else {
        fill
    }
}

/// A row of the sidebar under the pointer.
fn row_hover(t: &PocketTokens) -> rune::Color {
    lifted(t, 0.086)
}

/// The search box of the sidebar.
fn search_surface(t: &PocketTokens) -> rune::Color {
    lifted(t, 0.0745)
}

/// The border of the sidebar: quiet, but it shows between a list and a chat of 1 colour.
fn sidebar_border(t: &PocketTokens, tiled: bool) -> rune::Color {
    if t.is_light || t.is_lantern {
        if tiled { t.window_border } else { t.hair }
    } else {
        rune::theme::for_blend(t.body.alpha(if tiled { 0.06 } else { 0.07 }), t.pane)
    }
}

/// Memo version of `sidebar-panel` (`render_sidebar`). Kept cheap so unchanged poll ticks
/// produce the exact same hash and do not rebuild the sidebar.
pub(crate) fn sidebar_memo_version(s: &DesktopState) -> u64 {
    use std::hash::{Hash, Hasher};

    let sidebar_width_bucket = (s
        .sidebar_pane
        .width()
        .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
        / 8.0)
        .floor() as u32;

    let mut h = std::collections::hash_map::DefaultHasher::new();
    memo_versions::features_on(s, &mut h);
    if s.app.rail_dest == pp_state::RailDestination::Tools {
        for place in layout_slots::places(s) {
            place.action.hash(&mut h);
        }
        (s.app.inspector as u8, s.is_pip_shown(), s.peeks_enabled).hash(&mut h);
    }
    (
        (
            s.app.sessions_rev,
            s.app.active_session,
            s.app.rail_dest as u8,
            s.app.sidebar_tab as u8,
            s.app.sidebar_search.as_str(),
            s.sidebar_search_edit.text.as_str(),
            s.sidebar_search_edit.focused,
        ),
        (
            s.quiet_expanded,
            s.sidebar_limit,
            sidebar_width_bucket,
            s.app.expanded_families.len(),
            s.app.multi_selected.len(),
            s.app.tag_filter.len(),
            s.app.session_tags.len(),
            s.reviewing.as_deref(),
            s.app.session_details,
            s.app.density as u8,
        ),
        (
            s.app.connection.label(),
            s.app.user.role.as_str(),
            s.app.server_meta.home.as_deref(),
            s.app.guard.enabled,
            s.app.guard.ready,
            s.app.guard.available,
            sidebar::activity_boards_memo_key(s),
            account::account_memo_key(s),
            sheets_relay::relay_sidebar_memo_key(s),
            sheets_sandbox::sandbox_sidebar_memo_key(s),
            server_compat::feature_mask(s),
        ),
    )
        .hash(&mut h);
    h.finish()
}

/// Height of the macOS custom titlebar (`Titlebar::new(MAC_TITLEBAR_HEIGHT)`), AppKit's slim
/// one. The setup screen keeps a band this high above it. The workspace has no band: its panes
/// start at the top, and [`workspace_titlebar`] puts the window buttons over the rail.
pub const MAC_TITLEBAR_HEIGHT: f32 = 28.0;

/// Resolved geometry of the macOS top titlebar band for one frame, or `None` when no band
/// should be drawn (Linux/Windows, macOS full screen, or zero chrome insets).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MacTitlebarBand {
    pub(crate) height: f32,
    pub(crate) leading: f32,
    pub(crate) trailing: f32,
}

/// Computes the top titlebar band reserved above `root-workspace`.
///
/// - On Linux and Windows (`is_macos == false`), always returns `None` so native window frames
///   and the existing root layout are completely untouched.
/// - In macOS full screen (`is_full_screen == true`), returns `None` so the band collapses while
///   AppKit detaches the traffic lights into the auto-hiding full-screen menu bar.
/// - In macOS windowed mode, uses `insets.height` (or [`MAC_TITLEBAR_HEIGHT`] if leading/trailing
///   traffic-light insets are reported with a zero height), and collapses when all insets are 0.
pub(crate) fn mac_titlebar_band(
    is_macos: bool,
    is_full_screen: bool,
    insets: rune::ChromeInsets,
) -> Option<MacTitlebarBand> {
    if !is_macos || is_full_screen {
        return None;
    }
    let has_lights = insets.leading > 0.0 || insets.trailing > 0.0;
    let height = if insets.height > 0.0 {
        insets.height
    } else if has_lights {
        MAC_TITLEBAR_HEIGHT
    } else {
        return None;
    };
    Some(MacTitlebarBand {
        height,
        leading: insets.leading.max(0.0),
        trailing: insets.trailing.max(0.0),
    })
}

/// How far under the window's top edge the workspace's panes start.
const fn pane_top(tiled: bool) -> f32 {
    // The gap, and the pane's border.
    if tiled { ROOT_PAD + 1.0 } else { 0.0 }
}

/// The titlebar of the workspace: the 3 window buttons (54 to 60 pt wide, 14 pt high) over the rail,
/// on the middle line of the chat's top bar.
fn workspace_titlebar(tiled: bool) -> rune::Titlebar {
    let x = if tiled { 11.0 } else { 6.0 };
    let y = pane_top(tiled) + (topbar::BAR_H - 14.0) / 2.0;
    rune::Titlebar::new(MAC_TITLEBAR_HEIGHT).traffic_lights(x, y)
}

/// Root view of Pi Pocket Desktop (`AppSpec::view`).
pub fn render_root(s: &DesktopState, cx: &mut Cx<DesktopState>) -> El {
    render_root_for_platform(s, cx, cfg!(target_os = "macos"))
}

fn render_root_for_platform(s: &DesktopState, cx: &mut Cx<DesktopState>, is_macos: bool) -> El {
    crate::theme_kit::follow_system_scheme(cx);
    let sys_reduced = cx.system_reduced_motion();
    match s.app.motion {
        pp_state::MotionPref::Auto => {}
        pp_state::MotionPref::Full | pp_state::MotionPref::Fluid => cx.reduced_motion(false),
        pp_state::MotionPref::Reduced => cx.reduced_motion(true),
    }
    working_mark::follow_motion(s.app.motion);
    motion::follow(s.app.motion, sys_reduced);
    let k = build_kit_cached_for_state(s);
    crate::theme_kit::apply_view_defaults(cx, &k);
    let t = k.ext::<PocketTokens>().into_owned();
    let theme_key = (s.theme_memo_key(), motion::reduced());
    // The view reads the window width (not the height) to place the inspector.
    let window_w = cx.window_width();
    let tiled = s.app.tiling;
    let titlebar_band = if is_macos {
        mac_titlebar_band(true, cx.is_full_screen(), cx.chrome_insets())
    } else {
        None
    };
    if s.setup_shown() {
        let window = cx.window_size();
        if is_macos {
            cx.set_titlebar(rune::Titlebar::new(MAC_TITLEBAR_HEIGHT));
        }
        let top_inset = titlebar_band.map_or(0.0, |b| b.height);
        let screen = setup::render_setup(s, &k, window, top_inset);
        let geometry = overlays::OverlayGeometry { window, top_inset };
        let mut layer = overlays::render_overlays(s, &k, geometry);
        if !s.app.notices.is_empty() {
            layer.push(topbar::render_notices(s, &k));
        }
        layer.extend(widget_panes::render_quit(s, &k, &t));
        return rune_kit::root(
            window_frame(screen, titlebar_band, desk_surface(&t), is_macos),
            layer,
        )
        .on_focus_within_change(note_window_focus);
    }
    let root_pad = if tiled { ROOT_PAD } else { 0.0 };
    // The window buttons are on the right in a right-to-left system. The rail is not there, so
    // the band above the panes stays.
    let buttons_over_rail = titlebar_band.is_some_and(|b| b.trailing == 0.0);
    if is_macos {
        cx.set_titlebar(if titlebar_band.is_some_and(|b| b.trailing > 0.0) {
            rune::Titlebar::new(MAC_TITLEBAR_HEIGHT)
        } else {
            workspace_titlebar(tiled)
        });
    }
    let titlebar_band = titlebar_band.filter(|_| !buttons_over_rail);
    let overlay_top = if buttons_over_rail {
        // The window buttons end 1 pt above it.
        pane_top(tiled) + MAC_TITLEBAR_HEIGHT
    } else {
        titlebar_band.map_or(0.0, |b| b.height)
    };
    let root_top_pad = if tiled && titlebar_band.is_none() {
        ROOT_PAD
    } else {
        0.0
    };
    let root_gap = if tiled { ROOT_GAP } else { 0.0 };

    // Desktop theme wallpaper behind tiled window gaps (`web/theme.js` `--wallpaper`, P-054).
    let wallpaper_img = if tiled
        && s.theme_id == "desktop"
        && s.app.wallpaper
        && let Some(dt) = s.app.desktop_theme.as_ref()
        && dt.wallpaper
        && !dt.stamp.trim().is_empty()
    {
        s.request_theme_wallpaper(&dt.stamp);
        let key = format!("wallpaper:{}", dt.stamp);
        s.decoded_images
            .get(&key)
            .filter(|img| img.error().is_none())
    } else {
        None
    };

    let mut workspace = row()
        .key("root-workspace")
        .on_focus_within_change(note_workspace_focus)
        .on_selection_change(composer::note_quote_selection)
        .w_full()
        .min_h(0.0)
        .px(root_pad)
        .pt(root_top_pad)
        .pb(root_pad)
        .gap(root_gap)
        .fill(if wallpaper_img.is_some() {
            rune::Color::TRANSPARENT
        } else {
            desk_surface(&t)
        });

    // 1 + 2. Unified Left Navigation Window (Places Rail + Resizable Sidebar with zero gap)
    let peek_switch = (s.peeks_enabled, s.supports_peeks());
    let rail_ver = (memo_versions::rail_version(s), theme_key, peek_switch);

    let mut nav_window = row().key("nav-window").h_full().min_h(0.0).fill(rail_surface(&t));
    nav_window = if tiled {
        nav_window
            .radius(t.r_window)
            .border(1.0, sidebar_border(&t, true))
            .clip_rounded(t.r_window)
    } else if s.app.sidebar_folded {
        nav_window.border_sides([0.0, 1.0, 0.0, 0.0], sidebar_border(&t, false))
    } else {
        // The line is on the gutter, where the list ends.
        nav_window
    };
    let rail = memo("rail", rail_ver, || rail::render_rail(s, &k));
    let rail_room = if buttons_over_rail && !tiled { RAIL_EDGE_ROOM } else { 0.0 };
    let window_w = window_w - rail_room;
    nav_window = nav_window.child(if buttons_over_rail {
        // Room for the window buttons.
        col()
            .key("rail-under-window-buttons")
            .h_full()
            .min_h(0.0)
            .pt(topbar::BAR_H - 5.0)
            .px(rail_room / 2.0)
            .child(rail.grow(1.0).min_h(0.0))
    } else {
        rail
    });

    // The sidebar gives way before the conversation column gets under its floor (the saved
    // width stays as it is).
    let sb_max = sidebar_fit_max_with_tiling(window_w, tiled);
    let sb_width = (!s.app.sidebar_folded).then(|| {
        s.sidebar_pane
            .width()
            .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
            .min(sb_max)
    });
    let place_inspector = |window_w: f32| {
        place_inspector_with_tiling(
            window_w,
            sb_width,
            s.inspector_pane.width(),
            inspector_max_width(s.app.inspector),
            tiled,
        )
    };
    let insp_place = s.app.inspector.is_open().then(|| place_inspector(window_w));

    // The docks of widgets stand around the conversation and its panels. They give way first.
    let list_x = root_pad + rail_room + NAV_RAIL_W;
    let widget_shell = widget_panes::shell(
        s,
        cx,
        &widget_panes::Columns {
            main_x: list_x + root_gap + sb_width.map_or(0.0, |w| w + root_gap + GUTTER_W),
            top: root_top_pad + titlebar_band.map_or(0.0, |b| b.height),
            pad: root_pad,
            gap: root_gap,
            list: sb_width.map(|w| (list_x, w)),
            panel: insp_place
                .filter(|place| !place.overlay)
                .map_or(0.0, |place| place.width + GUTTER_W + 2.0 * root_gap),
            buttons: if is_macos { overlay_top } else { 0.0 },
        },
        tiled,
    );
    let beside = widget_shell.as_ref().map_or(0.0, |shell| {
        shell.taken(widget_panes::LEFT) + shell.taken(widget_panes::RIGHT)
    });
    // The conversation and its panels end above the bottom dock.
    let above_dock = |el: El| match widget_shell.as_ref().filter(|shell| shell.room(widget_panes::BOTTOM) > 0.0) {
        Some(shell) => el.h(shell.high()),
        None => el.h_full(),
    };
    let window_w = window_w - beside;
    let insp_place = insp_place.map(|place| {
        if place.overlay && beside > 0.0 {
            return place_inspector(window_w);
        }
        InspectorPlace { max_width: (place.max_width - beside).max(place.width), ..place }
    });

    let show_peeks = s.peeks_enabled
        && s.supports_peeks()
        && s.app.inspector != pp_state::InspectorTab::Peeks
        && s.workspace_board.is_none()
        && s.app.active_room().is_some();
    let peek_column = (show_peeks && insp_place.is_none())
        .then(|| place_inspector_with_tiling(window_w, sb_width, 340.0, 340.0, tiled))
        .filter(|place| !place.overlay);
    let peek_strip = show_peeks && peek_column.is_none();
    let overlaid = insp_place.is_some_and(|place| place.overlay);
    let peek_version = (
        (
            s.app.sessions_rev,
            s.app.peeks_rev,
            s.app.active_session,
            s.last_left_session,
        ),
        (
            s.peek_visibility.revision,
            s.app.user.role.as_str(),
            s.app.user.id.as_str(),
            s.app.server_meta.approval_rule.as_deref(),
        ),
        theme_key,
    );
    let strip = || {
        memo("peeks-strip", peek_version, || {
            peeks::render_strip(s, &k, &t)
        })
    };

    if let Some(sb_width) = sb_width {
        let width_bucket = (sb_width / 8.0).floor() as u32;
        let sidebar_ver = (sidebar_memo_version(s), width_bucket, theme_key, peek_switch);
        nav_window = nav_window.child(
            col()
                .key("sidebar-slot")
                .w(sb_width)
                .h_full()
                .min_h(0.0)
                .pb(widget_shell.as_ref().map_or(0.0, |shell| shell.room(widget_panes::SIDEBAR)))
                .child(memo("sidebar-panel", sidebar_ver, || {
                    sidebar::render_sidebar(s, &k, width_bucket as f32 * 8.0)
                })),
        );
    }

    workspace = workspace.child(nav_window);

    if !s.app.sidebar_folded {
        let gutter = resize_gutter(
            "sidebar-resize",
            ResizeKind::Sidebar,
            s.active_resize
                .is_some_and(|g| g.kind == ResizeKind::Sidebar),
            if tiled { rune::Color::TRANSPARENT } else { t.pane },
            t.brand,
            (SIDEBAR_MIN_WIDTH, sb_max),
            |s| s.sidebar_pane.width(),
            |s, w| {
                s.sidebar_pane
                    .set_width(w.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH))
            },
            1.0,
        );
        // Without tiles, the faint border is the line between the list and the chat.
        workspace = workspace.child(if tiled {
            gutter
        } else {
            gutter.border_sides([0.0, 0.0, 0.0, 1.0], sidebar_border(&t, false))
        });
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
        .min_w(MAIN_MIN_WIDTH_FLOOR)
        .fill(t.pane);
    if tiled {
        main_pane = main_pane
            .radius(t.r_window)
            .border(1.0, main_border)
            .clip_rounded(t.r_window);
    }

    // An overlay can cover the whole chat. Reserve the strip above it in that case.
    if peek_strip && overlaid {
        main_pane = main_pane.child(strip());
    }
    if let Some(banner) = server_compat::render_server_compat_banner(s, &k) {
        main_pane = main_pane.child(banner);
    }

    // Optional horizontal numbered session tabs strip (memoized)
    if s.app.show_session_tabs && !s.app.sessions.is_empty() {
        let tabs_ver = (s.app.sessions_rev, s.app.active_session, theme_key);
        main_pane = main_pane.child(memo("session-tabs", tabs_ver, || {
            topbar::render_session_tabs(s, &k)
        }));
    }

    let mut pills = widget_panes::render_pills(s, widget_shell.as_ref(), &k, &t);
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
            memo_versions::topbar_version(s, room, rid),
            theme_key,
            peek_switch,
        );
        let linked_ver = (
            (s.app.sessions_rev, rid, theme_key),
            // What the team bar shows of them.
            (
                room.subagents.len(),
                s.app.background_rev,
                s.app.work_cleared_at.get(&rid).copied().unwrap_or(0),
            ),
        );
        // One thin line ends the chat's head, with linked sessions or without.
        main_pane = main_pane.child(
            col()
                .key("chat-head")
                .w_full()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .child(memo(format!("topbar-{rid}"), topbar_ver, || {
                    topbar::render_topbar(s, room, &k)
                }))
                .child(memo(
                    format!("linked-sessions-bar-{rid}"),
                    linked_ver,
                    || topbar::render_linked_sessions_bar(s, room, &k),
                )),
        );

        if peek_strip && !overlaid {
            main_pane = main_pane.child(strip());
        }

        if s.view_cache.stale.contains(&rid) {
            main_pane = main_pane.child(
                row()
                    .key("view-cache-banner")
                    .w_full()
                    .px(12.0)
                    .py(5.0)
                    .items_center()
                    .fill(t.warn_soft)
                    .border_sides([1.0, 0.0, 1.0, 0.0], t.warn.alpha(0.35))
                    .child(
                        text("Showing the last copy from this device. Waiting for the server…")
                            .font(k.ty.small)
                            .color(t.text)
                            .flow(),
                    ),
            );
        }

        let transcript_area = col()
            .key("single-transcript-col")
            .grow(1.0)
            .w_full()
            .min_h(0.0)
            .child(transcript::render_transcript_pane(s, room, "primary", &k));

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
            // The jobs of worker sessions, the Stop-jobs box, and who may allow a call (X-101).
            (
                s.app.background_rev,
                s.team_bar_stop_jobs,
                s.app.server_meta.approval_rule.as_deref(),
                s.app.user.role.as_str(),
                s.app.user.id.as_str(),
                // A new peek changes what a working row does now (CG-02).
                s.app.peeks_rev,
            ),
        );

        main_pane = main_pane
            .child(transcript_area)
            .child(memo(format!("team-bar-wrap-{rid}"), team_bar_ver, || {
                boards::render_team_bar(s, room, &k)
            }));
        if let Some(pills) = pills.take() {
            main_pane = main_pane.child(pills);
        }
        main_pane = main_pane.child(composer::render_composer(s, room, &k));
    } else {
        main_pane = main_pane.child(home::render_home(s, &k));
    }

    if let Some(pills) = pills {
        main_pane = main_pane.child(pills.pb(8.0));
    }

    let active_room_ref = s.app.active_room();
    let status_ver = (memo_versions::status_version(s, active_room_ref), theme_key);
    main_pane = main_pane.child(memo("status-line", status_ver, || {
        status_line::render_status_line(s, active_room_ref, &k)
    }));

    // 4. Right Inspector Window (Files / Changes Diff / People / Peeks / Subagents / Design):
    // docked beside the conversation, or over it in a narrow window.
    let mut docked_inspector = None;
    if let Some(place) = insp_place {
        let frame = inspector::InspectorFrame {
            width: place.width,
            overlay: place.overlay,
        };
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
                    r.changes.as_ref().map(|c| {
                        (
                            c.repo.is_some(),
                            c.files.len(),
                            c.pi_only.len(),
                            c.pi_only.first().map(|p| (p.path.as_str(), p.entry_id)),
                        )
                    }),
                    r.files.len(),
                    r.subagents.len(),
                    r.artifacts.len(),
                    r.selected_diff_path.as_deref(),
                    r.selected_diff_patch.as_ref().map(String::len),
                    r.selected_file_path.as_deref(),
                    r.selected_file_view
                        .as_ref()
                        .map(|f| (f.path.as_str(), f.size, r.selected_file_line)),
                )
            });
            let insp_ver = (
                (
                    frame.overlay,
                    inspector::header_version(s, frame),
                    (s.supports_peeks(), s.peek_visibility.revision),
                    s.app.inspector as u8,
                    s.app.sessions_rev,
                    s.app.diff_split,
                    s.diff_wrap,
                    s.diff_selected_idx,
                    s.app.viewed_diffs.len(),
                    s.app.peeks_rev,
                    s.app.subagents_board.len(),
                    s.decoded_images.len(),
                ),
                (
                    insp_room_sig,
                    s.app.user.role.as_str(),
                    // Peeks: who may allow a call (X-130).
                    s.app.server_meta.approval_rule.as_deref(),
                    s.app.user.id.as_str(),
                    s.file_filter_edit.text.as_str(),
                    theme_key,
                ),
            );
            memo("inspector-window", insp_ver, || {
                inspector::render_inspector(s, &k, frame)
            })
        } else {
            inspector::render_inspector(s, &k, frame)
        };
        let slot = col()
            .key("inspector-slot")
            .w(place.width)
            .min_h(0.0)
            .child(insp_el);
        if place.overlay {
            // Over the conversation, right-aligned and full height (pinned to the top, right
            // and bottom inside the main pane's border), under its rounded clip. No resize
            // gutter in this mode.
            let edge = if tiled { 1.0 } else { 0.0 };
            let top = edge + if peek_strip { peeks::STRIP_HEIGHT } else { 0.0 };
            main_pane = main_pane.child(slot.pin(None, Some(top), Some(edge), Some(edge)));
        } else {
            docked_inspector = Some((above_dock(slot), place.max_width));
        }
    }

    if let Some(slot) = widget_shell.as_ref().and_then(|shell| shell.slot(widget_panes::LEFT)) {
        workspace = workspace.child(slot);
    }
    workspace = workspace.child(above_dock(main_pane));

    if let Some((slot, fit_max)) = docked_inspector {
        workspace = workspace
            .child(resize_gutter(
                "inspector-resize",
                ResizeKind::Inspector,
                s.active_resize
                    .is_some_and(|g| g.kind == ResizeKind::Inspector),
                if tiled { rune::Color::TRANSPARENT } else { t.pane },
                t.brand,
                (INSPECTOR_MIN_WIDTH, fit_max),
                |s| s.inspector_pane.width(),
                |s, w| {
                    let max_w = inspector_max_width(s.app.inspector);
                    s.inspector_pane
                        .set_width(w.clamp(INSPECTOR_MIN_WIDTH, max_w));
                },
                -1.0,
            ))
            .child(slot);
    }

    if let Some(place) = peek_column {
        let mut panel = col()
            .key("peeks-column")
            .w(place.width)
            .min_h(0.0)
            .fill(t.panel);
        if tiled {
            panel = panel
                .radius(t.r_window)
                .border(1.0, t.window_border)
                .clip_rounded(t.r_window);
        }
        workspace = workspace.child(above_dock(panel).child(memo("peeks-tab", peek_version, || {
            peeks::render_peeks_tab(s, &k, &t)
        })));
    }

    if let Some(slot) = widget_shell.as_ref().and_then(|shell| shell.slot(widget_panes::RIGHT)) {
        workspace = workspace.child(slot);
    }

    // Widgets are above the workspace and below all menus, dialogs and PiP.
    let mut overlay_layer = widget_panes::render_layer(s, widget_shell.as_ref(), &k, &t);
    // Floating PiP window sits beneath modals/launcher/overlays so Appearance & Model picker draw
    // cleanly above it while floating PiP stays above the workspace (`web/pip.js` z-index 18).
    if s.pip_float.open {
        let top_inset = overlay_top;
        let (win_w, win_h) = cx.window_size();
        overlay_layer.extend(sheets_tools::render_floating_pip_overlay(
            s, &k, win_w, win_h, top_inset,
        ));
    }
    let overlay_geometry = overlays::OverlayGeometry {
        window: cx.window_size(),
        top_inset: overlay_top,
    };
    overlay_layer.extend(overlays::render_overlays(s, &k, overlay_geometry));
    // SH-02: an overlay that opened while nothing had focus gives focus to the composer when
    // it closes. With an opener, Rune's modal layer gives focus back to it.
    if !s.workspace_had_focus && s.app.active_session.is_some() {
        overlay_layer = overlay_layer
            .into_iter()
            .map(|o| o.focus_return(COMPOSER_FOCUS))
            .collect();
    }
    // X-185: the Reply pill sits next to the selected lines. The view reads their boxes only
    // while a released selection holds a passage, so a drag does not run it every frame.
    if let Some(pick) = s.reply_selection.as_deref() {
        let rects = cx.selection_rects();
        let view = (!pick.bounds.is_empty())
            .then(|| cx.layout(&pick.bounds))
            .flatten();
        if let Some(pill) = composer::render_reply_pill(s, &rects, view, &k) {
            overlay_layer.push(pill);
        }
    }
    if !s.app.notices.is_empty() || !s.undo_archive_ids.is_empty() {
        overlay_layer.push(topbar::render_notices(s, &k));
    }
    overlay_layer.extend(widget_panes::render_quit(s, &k, &t));
    if let Some(guide) = s.active_resize {
        let guide_top = titlebar_band.map_or(ROOT_PAD, |b| b.height + root_top_pad);
        overlay_layer.push(render_resize_guide_overlay_at(guide, guide_top, &k, &t));
    }
    let band_fill = if wallpaper_img.is_some() {
        rune::Color::TRANSPARENT
    } else {
        desk_surface(&t)
    };
    let root_surface = if buttons_over_rail {
        // The panes start at the top of the window. Where they have no control in the strip as
        // high as the chat's top bar, this layer below them moves the window. The session tabs
        // push that bar down.
        let tabs = s.app.show_session_tabs && !s.app.sessions.is_empty();
        let tabs_h = if tabs { topbar::TABS_H } else { 0.0 };
        el().key("root-window-frame")
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(
                el().key("mac-titlebar-band")
                    .w_full()
                    .h(pane_top(tiled) + tabs_h + topbar::BAR_H)
                    .pin(Some(0.0), Some(0.0), Some(0.0), None)
                    .window_drag(),
            )
            .child(workspace.h_full())
    } else {
        window_frame(workspace, titlebar_band, band_fill, is_macos)
    };
    let root_content = if let Some(img) = wallpaper_img {
        el().key("root-backdrop")
            .w_full()
            .h_full()
            .min_h(0.0)
            .fill(desk_surface(&t))
            .child(
                el().key("desktop-wallpaper")
                    .w_full()
                    .h_full()
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .pixels_fit(img.pixels(), rune::SurfaceFit::Fill)
                    .a11y_hidden(),
            )
            .child(root_surface)
    } else {
        root_surface
    };
    rune_kit::root(root_content, overlay_layer)
        .on_focus_within_change(note_window_focus)
        .on_paste(sheets_tools::handle_browser_stage_paste)
}

/// The window's content under the macOS titlebar band.
fn window_frame(
    content: El,
    titlebar_band: Option<MacTitlebarBand>,
    band_fill: rune::Color,
    is_macos: bool,
) -> El {
    if !is_macos {
        return content.h_full();
    }
    // Keep the content under a stable frame parent on macOS so entering or leaving full screen
    // collapses `mac-titlebar-band` without remounting the workspace tree.
    let mut frame = col()
        .key("root-window-frame")
        .w_full()
        .h_full()
        .min_h(0.0);
    if let Some(band) = titlebar_band {
        let titlebar = row()
            .key("mac-titlebar-band")
            .w_full()
            .h(band.height)
            .min_h(band.height)
            .pl(band.leading)
            .pr(band.trailing)
            .fill(band_fill)
            .window_drag();
        frame = frame.child(titlebar);
    }
    frame.child(content.grow(1.0))
}

/// The composer's text area is the first control in this box that can take focus.
const COMPOSER_FOCUS: &str = "composer-card-inner";

/// Whether focus currently sits inside a modal layer rendered within `root-workspace` (X-233).
pub(crate) fn focus_in_workspace_modal(tx: &rune::Tx) -> bool {
    if tx.focus_within("composer-send-mode-menu")
        || tx.focus_within("family-filter-menu")
        || tx.focus_within("family-sort-menu")
    {
        return true;
    }
    tx.focused_path().is_some_and(|path| {
        path.split('/')
            .any(|seg| seg.starts_with("topbar-more-menu-"))
    })
}

/// SH-02 / X-233: focus came into the workspace, or left it. It keeps its value when focus goes
/// into an overlay (the overlay's opener had focus) or into an in-workspace modal layer (such as
/// the top-bar More menu), so a redraw while that modal is open does not drop the composer
/// fallback.
fn note_workspace_focus(s: &mut DesktopState, within: bool, tx: &mut rune::Tx) {
    if within {
        if !focus_in_workspace_modal(tx) {
            s.workspace_had_focus = true;
        }
    } else if tx.focused().is_none() {
        s.workspace_had_focus = false;
    }
}

/// SH-02: focus left the window's content: nothing has focus. While an overlay is open, the
/// value stays: focus goes nowhere for a moment when a menu row opens a sheet in the menu's
/// place, and the sheet keeps the menu's opener.
fn note_window_focus(s: &mut DesktopState, within: bool, _tx: &mut rune::Tx) {
    let overlay_open = s.app.active_modal.is_some()
        || s.overlay.is_some()
        || s.app.launcher_open
        || s.pip_float.open;
    if !within && !overlay_open {
        s.workspace_had_focus = false;
    }
}

const INSPECTOR_MIN_WIDTH: f32 = 280.0;
const INSPECTOR_MAX_WIDTH: f32 = 760.0;
const DESIGN_INSPECTOR_MAX_WIDTH: f32 = 960.0;
const CHANGES_INSPECTOR_MAX_WIDTH: f32 = 960.0;

const SIDEBAR_MIN_WIDTH: f32 = 220.0;
const SIDEBAR_MAX_WIDTH: f32 = 480.0;

/// Padding of `root-workspace` on each side.
const ROOT_PAD: f32 = 8.0;
/// Gap between the windows of `root-workspace`.
const ROOT_GAP: f32 = 6.0;
/// Width of a resize gutter.
const GUTTER_W: f32 = 4.0;
/// Width of `nav-window` with the sidebar folded: the 64 pt Places rail (the window border
/// is drawn inside it and takes no width).
const NAV_RAIL_W: f32 = 64.0;
/// How much wider the rail is under the window buttons at the edge of the window (no tiling), so
/// that they stay clear of the rail's edge and of the window's corner.
const RAIL_EDGE_ROOM: f32 = 8.0;
/// The narrowest the conversation column gets while the inspector is docked beside it. The
/// top bar moves its buttons into "More" and keeps 150 pt for its title, and the status line
/// drops items by priority. The composer toolbar (attach, model chip, Plan, history, send)
/// needs about 360 pt with a short model name plus 28 pt of card padding: VERIFY-01 shows it
/// whole in a 406 pt column at 1280 x 800. The web keeps at least 368 px for the
/// conversation when a panel docks (`web/style.css`, `.layout:is(.filing, …) > .pane`).
/// Below this the inspector shrinks first, down to [`INSPECTOR_MIN_WIDTH`], and then draws
/// over the conversation.
const MAIN_MIN_WIDTH: f32 = 400.0;
/// The flex floor of `main-pane` when nothing is docked beside it (a narrow window with a
/// wide sidebar).
const MAIN_MIN_WIDTH_FLOOR: f32 = 320.0;
/// At this window width and below, the inspector draws over the conversation and does not
/// dock beside it (web: panels go over the conversation below 1100 px).
const INSPECTOR_OVERLAY_MAX_WINDOW: f32 = 1100.0;
/// In overlay mode, a strip of conversation narrower than this beside the inspector is not
/// useful: the inspector then covers the whole column, as the web panel does.
const OVERLAY_MIN_REST: f32 = 240.0;

/// Exact horizontal offset of `sidebar-slot` from the left edge of the window:
/// `8.0` root workspace padding + `1.0` `nav-window` border + `64.0` Places rail width.
const SIDEBAR_GUIDE_LEFT_OFFSET: f32 = 8.0 + 1.0 + 64.0;

/// The widest the sidebar can show in a window `window_w` wide and keep the conversation
/// column at [`MAIN_MIN_WIDTH_FLOOR`] or wider (never under [`SIDEBAR_MIN_WIDTH`]).
#[allow(dead_code)]
fn sidebar_fit_max(window_w: f32) -> f32 {
    sidebar_fit_max_with_tiling(window_w, true)
}

fn sidebar_fit_max_with_tiling(window_w: f32, tiled: bool) -> f32 {
    let pad = if tiled { ROOT_PAD } else { 0.0 };
    let gap = if tiled { ROOT_GAP } else { 0.0 };
    let room = window_w - 2.0 * pad - NAV_RAIL_W - 2.0 * gap - GUTTER_W - MAIN_MIN_WIDTH_FLOOR;
    room.floor().clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
}

/// Where and how wide the inspector shows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct InspectorPlace {
    /// Width of `inspector-slot`.
    width: f32,
    /// The inspector draws over the conversation column, not beside it.
    overlay: bool,
    /// The widest the docked inspector can get in this window (the resize gutter's limit).
    max_width: f32,
}

/// Places the inspector in a window `window_w` wide, with the sidebar `sidebar_w` wide (or
/// folded), for a saved inspector width `wanted` and a tab limit `tab_max`.
///
/// Docked: the inspector takes `wanted`, but never so much that the conversation gets less
/// than [`MAIN_MIN_WIDTH`]; it shrinks first, down to [`INSPECTOR_MIN_WIDTH`]. When even that
/// does not fit, or the window is [`INSPECTOR_OVERLAY_MAX_WINDOW`] wide or less, it draws over
/// the conversation column, right-aligned (L-004).
#[allow(dead_code)]
fn place_inspector(
    window_w: f32,
    sidebar_w: Option<f32>,
    wanted: f32,
    tab_max: f32,
) -> InspectorPlace {
    place_inspector_with_tiling(window_w, sidebar_w, wanted, tab_max, true)
}

fn place_inspector_with_tiling(
    window_w: f32,
    sidebar_w: Option<f32>,
    wanted: f32,
    tab_max: f32,
    tiled: bool,
) -> InspectorPlace {
    let pad = if tiled { ROOT_PAD } else { 0.0 };
    let gap = if tiled { ROOT_GAP } else { 0.0 };
    let wanted = wanted.clamp(INSPECTOR_MIN_WIDTH, tab_max);
    let nav = NAV_RAIL_W + sidebar_w.map_or(0.0, |w| w + gap + GUTTER_W);
    // The conversation column with nothing docked beside it.
    let main_alone = (window_w - 2.0 * pad - nav - gap).max(0.0);
    // What the docked inspector can take: its gutter and two gaps come out of the column.
    let dock_max = (main_alone - 2.0 * gap - GUTTER_W - MAIN_MIN_WIDTH).floor();
    if window_w > INSPECTOR_OVERLAY_MAX_WINDOW && dock_max >= INSPECTOR_MIN_WIDTH {
        let max_width = tab_max.min(dock_max);
        return InspectorPlace {
            width: wanted.min(max_width),
            overlay: false,
            max_width,
        };
    }
    // The inspector sits inside the 1 pt border of the main pane on each side when tiled.
    let border_inset = if tiled { 2.0 } else { 0.0 };
    let inner = main_alone.max(MAIN_MIN_WIDTH_FLOOR) - border_inset;
    let width = if inner - wanted < OVERLAY_MIN_REST {
        inner
    } else {
        wanted
    };
    InspectorPlace {
        width,
        overlay: true,
        max_width: width,
    }
}

fn inspector_max_width(tab: pp_state::InspectorTab) -> f32 {
    match tab {
        pp_state::InspectorTab::Design => DESIGN_INSPECTOR_MAX_WIDTH,
        pp_state::InspectorTab::Changes => CHANGES_INSPECTOR_MAX_WIDTH,
        _ => INSPECTOR_MAX_WIDTH,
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
    idle_fill: rune::Color,
    hover_color: rune::Color,
    bounds: (f32, f32),
    get_w: fn(&DesktopState) -> f32,
    set_w: fn(&mut DesktopState, f32),
    dir: f32,
) -> El {
    let base_fill = if active {
        hover_color.alpha(0.75)
    } else {
        idle_fill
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
        .on_drag(move |s: &mut DesktopState, drag, tx| {
            tx.instant();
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
#[cfg_attr(not(test), allow(dead_code))]
fn render_resize_guide_overlay(guide: ActiveResizeGuide, k: &Kit, t: &PocketTokens) -> El {
    render_resize_guide_overlay_at(guide, ROOT_PAD, k, t)
}

fn render_resize_guide_overlay_at(
    guide: ActiveResizeGuide,
    top_pad: f32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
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
            .pt(top_pad)
            .pb(8.0)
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
            .pt(top_pad)
            .pb(8.0)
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
    fn the_dark_pocket_sidebar_has_the_colours_of_the_web() {
        let mut st = DesktopState::default();
        st.app.look = pp_state::ThemeLook::Pocket;
        st.select_theme_id("pocket-dark");
        let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();
        let list = sidebar_surface(&t);
        for (what, color, web) in [
            ("rail", rail_surface(&t), "#111318"),
            ("list", list, "#14161b"),
            ("open row", sidebar::open_row_fill(list, &t), "#2f2324"),
            ("hover", row_hover(&t), "#22242a"),
            ("search", search_surface(&t), "#202228"),
            ("tabs", tab_surfaces(&t).0, "#060709"),
            ("active tab", tab_surfaces(&t).1, "#303238"),
            ("around the windows", desk_surface(&t), "#030405"),
        ] {
            let hex = |c: f32| (c * 255.0).round() as u8;
            let [r, g, b, _] = color.premul_srgb(1.0);
            assert_eq!(format!("#{:02x}{:02x}{:02x}", hex(r), hex(g), hex(b)), web, "{what}");
        }
    }

    #[test]
    fn dark_sidebars_stay_close_to_the_chat_and_keep_their_contrast() {
        use crate::theme_kit::{contrast_ratio, relative_luminance};
        for pal in pp_state::PALETTES.iter().filter(|pal| !pal.is_light) {
            let mut st = DesktopState::default();
            st.app.look = pp_state::ThemeLook::Pocket;
            st.select_theme_id(pal.id);
            let t = *build_kit_cached_for_state(&st).ext::<PocketTokens>();
            let (list, rail) = (sidebar_surface(&t), rail_surface(&t));
            let light = relative_luminance;
            assert!(light(rail) <= light(list) && light(list) <= light(t.pane), "{}", pal.id);
            assert!(contrast_ratio(list, t.pane) < 1.12, "{}: the list is a hole", pal.id);
            assert!(contrast_ratio(rail, t.pane) < 1.25, "{}: the rail is a hole", pal.id);

            let selected = sidebar::open_row_fill(list, &t);
            let draft = contrast_ratio(sidebar::accent_text(selected, &t), selected);
            assert!(draft >= 4.5, "{} draft: {draft:.2}", pal.id);
            for (at, fill) in [
                ("rail", rail),
                ("list", list),
                ("hover", row_hover(&t)),
                ("open", selected),
                ("tabs", tab_surfaces(&t).0),
                ("search", search_surface(&t)),
            ] {
                let time = if at == "open" { sidebar::open_row_muted(&t) } else { t.muted };
                for (what, ink) in [("title", t.body), ("time", time)] {
                    let ratio = contrast_ratio(ink, fill);
                    assert!(ratio >= 4.5, "{} {at} {what}: {ratio:.2}", pal.id);
                }
                for (what, ink) in [("brand", t.brand), ("warn", t.warn), ("err", t.err)] {
                    let ratio = contrast_ratio(ink, fill);
                    assert!(ratio >= 3.0, "{} {at} {what} mark: {ratio:.2}", pal.id);
                }
            }
            assert!(contrast_ratio(t.text, tab_surfaces(&t).1) >= 4.5, "{} active tab", pal.id);
            let shows = contrast_ratio(selected, list);
            assert!(shows >= 1.12, "{}: the open row does not show: {shows:.3}", pal.id);
        }
    }

    #[test]
    fn ghost_resize_drag_defers_pane_mutation_until_release() {
        let mut s = DesktopState::new_with_demo(None, None, true);
        s.sidebar_pane.set_width(300.0);
        let bounds = (220.0, 480.0);
        let get_sb = |st: &DesktopState| st.sidebar_pane.width();
        let set_sb =
            |st: &mut DesktopState, w: f32| st.sidebar_pane.set_width(w.clamp(220.0, 480.0));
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
        let _insp_el = inspector::render_inspector(
            &s,
            &k,
            inspector::InspectorFrame {
                width: 920.0,
                overlay: false,
            },
        );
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

    use crate::text_flow::check::{horizontal_overflows, rect_of};
    use pp_protocol::types::{ConversationId, PresencePerson};
    use pp_state::InspectorTab;
    use rune::{Env, Runtime};

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    /// The main demo session with the inspector open on `tab`.
    fn inspector_state(tab: InspectorTab) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.open_inspector(tab);
        st.app.inspector = tab;
        st
    }

    /// The inspector stays inside the window, Close is fully visible, and nothing in the
    /// workspace runs past its parent.
    fn assert_inspector_inside(rt: &Runtime<DesktopState>, (w, h): (f32, f32), label: &str) {
        let slot = rect_of(rt, "inspector-slot");
        assert!(
            slot[0] >= 0.0 && slot[0] + slot[2] <= w + 0.5,
            "{label}: inspector-slot {slot:?} runs past the window width {w}"
        );
        let close = rect_of(rt, "insp-close");
        assert!(
            close[0] >= slot[0] - 0.5
                && close[0] + close[2] <= (slot[0] + slot[2]).min(w) + 0.5
                && close[1] >= 0.0
                && close[1] + close[3] <= h + 0.5,
            "{label}: insp-close {close:?} is not fully inside the window {w}x{h} (slot {slot:?})"
        );
        let strip = rect_of(rt, "inspector-tabs-strip");
        assert!(
            strip[0] + strip[2] <= close[0] + 0.5,
            "{label}: the tab strip {strip:?} covers insp-close {close:?}"
        );
        let ws = rect_of(rt, "root-workspace");
        assert!(
            ws[0] + ws[2] <= w + 0.5,
            "{label}: root-workspace {ws:?} wider than {w}"
        );
        let found: Vec<String> = horizontal_overflows(rt)
            .into_iter()
            .filter(|o| o.within("root-workspace"))
            .map(|o| o.to_string())
            .collect();
        assert!(
            found.is_empty(),
            "{label}: {} element(s) run past their parent:\n{}",
            found.len(),
            found.join("\n")
        );
    }

    #[test]
    fn l004_changes_inspector_fits_the_window_at_common_sizes() {
        for (size, overlay) in [
            ((900.0, 700.0), true),
            ((1100.0, 800.0), true),
            ((1280.0, 800.0), false),
            ((1440.0, 900.0), false),
        ] {
            let rt = run(inspector_state(InspectorTab::Changes), size);
            let label = format!("Changes at {}x{}", size.0, size.1);
            assert_inspector_inside(&rt, size, &label);
            assert_eq!(
                !has_key(&rt, "inspector-resize"),
                overlay,
                "{label}: overlay mode expected {overlay} (the resize gutter shows only when docked)"
            );
            let main = rect_of(&rt, "main-pane");
            let slot = rect_of(&rt, "inspector-slot");
            if overlay {
                assert!(
                    slot[0] >= main[0] && slot[0] + slot[2] <= main[0] + main[2] + 0.5,
                    "{label}: the overlay inspector {slot:?} must sit over main-pane {main:?}"
                );
                assert!(
                    (slot[1] - (main[1] + 1.0)).abs() <= 0.5
                        && (slot[1] + slot[3] - (main[1] + main[3] - 1.0)).abs() <= 0.5,
                    "{label}: the overlay inspector {slot:?} must take the full height of {main:?}"
                );
            } else {
                assert!(
                    main[2] >= MAIN_MIN_WIDTH - 0.5,
                    "{label}: main-pane {main:?} is under {MAIN_MIN_WIDTH} pt"
                );
            }
        }
    }

    #[test]
    fn l004_every_inspector_tab_fits_at_900() {
        for tab in [
            InspectorTab::Files,
            InspectorTab::Changes,
            InspectorTab::Subagents,
            InspectorTab::Design,
            InspectorTab::Browser,
        ] {
            let rt = run(inspector_state(tab), (900.0, 700.0));
            assert_inspector_inside(&rt, (900.0, 700.0), &format!("tab {tab:?} at 900x700"));
        }
    }

    #[test]
    fn l004_inspector_shrinks_before_the_conversation_and_keeps_the_saved_width() {
        let wide = place_inspector(1440.0, Some(300.0), 760.0, INSPECTOR_MAX_WIDTH);
        assert!(!wide.overlay);
        // 1440 - 16 - 64 - 310 - 6 = 1044 for main + inspector; 16 for gutter and gaps.
        assert_eq!(wide.width, 1044.0 - 16.0 - MAIN_MIN_WIDTH);
        assert_eq!(wide.max_width, wide.width);

        let roomy = place_inspector(1920.0, Some(300.0), 460.0, INSPECTOR_MAX_WIDTH);
        assert_eq!((roomy.width, roomy.overlay), (460.0, false));

        // Not even the minimum inspector fits beside the minimum conversation: overlay.
        let tight = place_inspector(1180.0, Some(480.0), 460.0, INSPECTOR_MAX_WIDTH);
        assert!(tight.overlay, "{tight:?}");

        // At 1100 and below: always overlay; a thin strip of conversation is not kept.
        let narrow = place_inspector(1100.0, None, 460.0, INSPECTOR_MAX_WIDTH);
        assert_eq!((narrow.width, narrow.overlay), (460.0, true));
        let covered = place_inspector(900.0, Some(300.0), 460.0, INSPECTOR_MAX_WIDTH);
        assert!(covered.overlay);
        assert_eq!(covered.width, 900.0 - 16.0 - 64.0 - 310.0 - 6.0 - 2.0);

        // The saved width does not change when the window is narrow.
        let mut st = inspector_state(InspectorTab::Changes);
        st.inspector_pane.set_width(700.0);
        let rt = run(st, (1280.0, 800.0));
        assert_eq!(rt.state.inspector_pane.width(), 700.0);
        assert!(rect_of(&rt, "inspector-slot")[2] < 700.0);
    }

    #[test]
    fn l004_wide_sidebar_gives_way_to_the_conversation_floor() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.sidebar_pane.set_width(480.0);
        let rt = run(st, (860.0, 600.0));
        let main = rect_of(&rt, "main-pane");
        let ws = rect_of(&rt, "root-workspace");
        assert!(main[2] >= MAIN_MIN_WIDTH_FLOOR - 0.5, "main-pane {main:?}");
        assert!(
            main[0] + main[2] <= ws[0] + ws[2] - ROOT_PAD + 0.5,
            "main {main:?} ws {ws:?}"
        );
        assert_eq!(rt.state.sidebar_pane.width(), 480.0);
    }

    /// The stray `G` of L-026 was the Design tab's palette icon, cut by the edge of the
    /// scrolling tab strip. Every tab must now sit fully inside the strip.
    #[test]
    fn l026_inspector_tabs_are_never_cut_at_the_strip_edge() {
        for (window, pane) in [
            ((1280.0, 800.0), 460.0),
            ((1440.0, 900.0), 280.0),
            ((1440.0, 900.0), 340.0),
            ((1440.0, 900.0), 420.0),
            ((1440.0, 900.0), 600.0),
            ((1100.0, 800.0), 460.0),
        ] {
            let mut st = inspector_state(InspectorTab::Changes);
            st.inspector_pane.set_width(pane);
            if let Some(room) = st.app.active_room_mut() {
                room.artifacts.clear();
            }
            let rt = run(st, window);
            let label = format!("window {window:?}, inspector {pane}");
            let strip = rect_of(&rt, "inspector-tabs-strip");
            for e in rt.elements() {
                let Some(key) = e.key.as_deref() else {
                    continue;
                };
                if e.exiting || !key.starts_with("insp-tab-wrap-") {
                    continue;
                }
                assert!(
                    e.rect[0] >= strip[0] - 0.5
                        && e.rect[0] + e.rect[2] <= strip[0] + strip[2] + 0.5,
                    "{label}: tab `{key}` {:?} is cut by the strip {strip:?}",
                    e.rect
                );
            }
            assert_inspector_inside(&rt, window, &label);
        }
    }

    const SWFIX5_TABS: [(InspectorTab, &str, &str); 8] = [
        (InspectorTab::Files, "insp-tab-Files", "Files"),
        (InspectorTab::Changes, "insp-tab-Diff", "Diff"),
        (InspectorTab::People, "insp-tab-People", "People"),
        (InspectorTab::Peeks, "insp-tab-Peeks", "Peeks"),
        (InspectorTab::Subagents, "insp-tab-Agents", "Agents"),
        (InspectorTab::Browser, "insp-tab-Web", "Web"),
        (InspectorTab::Pip, "insp-tab-PiP", "PiP"),
        (InspectorTab::Design, "insp-tab-Design", "Design"),
    ];

    /// Minimum right-edge safety margin (in points) inside `inspector-tabs-strip` for the
    /// non-scrolling layout so font-metric differences across platforms never clip a tab.
    const SWFIX5_STRIP_MARGIN: f32 = 12.0;

    fn swfix5_seed_artifacts(st: &mut DesktopState, count: usize) {
        if let Some(room) = st.app.active_room_mut() {
            room.artifacts = (0..count)
                .map(|i| pp_protocol::types::SessionArtifact {
                    id: format!("swfix5-art-{i}"),
                    title: format!("Artifact {i}"),
                    r#type: "html".into(),
                    current: 1,
                    versions: 1,
                    size: 128,
                    updated_at: 1,
                    ..Default::default()
                })
                .collect();
        }
    }

    fn swfix5_set_counts(
        st: &mut DesktopState,
        changes: usize,
        online: usize,
        running: usize,
        artifacts: usize,
    ) {
        for sess in &mut st.app.sessions {
            sess.busy = false;
            sess.waiting = false;
        }
        if let Some(room) = st.app.active_room_mut() {
            room.changes = Some(pp_protocol::types::ChangesResponse {
                files: (0..changes)
                    .map(|i| pp_protocol::types::ChangedFile {
                        path: format!("src/file_{i}.rs"),
                        kind: "M".into(),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            });
            room.presence = (0..online)
                .map(|i| PresencePerson {
                    id: format!("p-{i}"),
                    name: format!("Person {i}"),
                    role: String::new(),
                    tabs: 1,
                    typing: None,
                    away: Some(false),
                })
                .collect();
            room.subagents = (0..running)
                .map(|i| pp_protocol::types::SubagentSummary {
                    conversation_id: (i as u64) + 9000,
                    name: format!("agent-{i}"),
                    busy: true,
                    ..Default::default()
                })
                .collect();
        }
        swfix5_seed_artifacts(st, artifacts);
    }

    fn assert_swfix5_strip_fits(
        rt: &Runtime<DesktopState>,
        window: (f32, f32),
        expect_artifacts: bool,
        label: &str,
    ) {
        let strip = rect_of(rt, "inspector-tabs-strip");
        let strip_right = strip[0] + strip[2];
        let limit_right = strip_right - SWFIX5_STRIP_MARGIN + 0.5;
        let els = rt.elements();

        for &(_, tab_key, name_prefix) in &SWFIX5_TABS {
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(tab_key))
                .unwrap_or_else(|| panic!("{label}: missing live tab `{tab_key}`"));
            assert_eq!(el.role, "tab", "{label}: `{tab_key}` must keep role tab");
            assert!(el.focusable, "{label}: `{tab_key}` must stay focusable");
            let acc = el.accessible_name.as_deref().unwrap_or_default();
            assert!(
                acc.starts_with(name_prefix),
                "{label}: `{tab_key}` accessible name {acc:?} must start with {name_prefix:?}"
            );
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "{label}: `{tab_key}` hit target {:?} must be at least 24x24 pt",
                el.target
            );
            let right = el.rect[0] + el.rect[2];
            assert!(
                el.rect[0] >= strip[0] - 0.5 && right <= limit_right,
                "{label}: `{tab_key}` rect {:?} (right {right:.2}) violates strip {strip:?} \
                 (right {strip_right:.2}, margin >= {SWFIX5_STRIP_MARGIN} pt)",
                el.rect
            );
        }

        if expect_artifacts {
            let art = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("insp-artifacts-trigger"))
                .unwrap_or_else(|| panic!("{label}: missing live `insp-artifacts-trigger`"));
            assert_eq!(
                art.role, "button",
                "{label}: artifacts trigger must keep role button"
            );
            assert!(
                art.focusable,
                "{label}: artifacts trigger must stay focusable"
            );
            assert!(
                art.target[2] >= 24.0 && art.target[3] >= 24.0,
                "{label}: artifacts trigger hit target {:?} must be at least 24x24 pt",
                art.target
            );
            let art_right = art.rect[0] + art.rect[2];
            assert!(
                art.rect[0] >= strip[0] - 0.5 && art_right <= limit_right,
                "{label}: `insp-artifacts-trigger` rect {:?} (right {art_right:.2}) violates \
                 strip {strip:?} (right {strip_right:.2}, margin >= {SWFIX5_STRIP_MARGIN} pt)",
                art.rect
            );
        }

        let header_issues: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref().is_some_and(|k| {
                    k.starts_with("insp-tab-") || k == "insp-artifacts-trigger" || k == "insp-close"
                })
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            header_issues.is_empty(),
            "{label}: inspector header must have zero a11y audit issues, got {header_issues:#?}"
        );
        let slot = rect_of(rt, "inspector-slot");
        assert!(
            slot[0] >= 0.0 && slot[0] + slot[2] <= window.0 + 0.5,
            "{label}: inspector-slot {slot:?} runs past the window width {}",
            window.0
        );
        let close = rect_of(rt, "insp-close");
        assert!(
            close[0] >= slot[0] - 0.5
                && close[0] + close[2] <= (slot[0] + slot[2]).min(window.0) + 0.5
                && close[1] >= 0.0
                && close[1] + close[3] <= window.1 + 0.5,
            "{label}: insp-close {close:?} is not fully inside the window {}x{} (slot {slot:?})",
            window.0,
            window.1
        );
        assert!(
            strip_right <= close[0] + 0.5,
            "{label}: the tab strip {strip:?} covers insp-close {close:?}"
        );
        let header_overflows: Vec<String> = horizontal_overflows(rt)
            .into_iter()
            .filter(|o| o.within("inspector-header"))
            .map(|o| o.to_string())
            .collect();
        assert!(
            header_overflows.is_empty(),
            "{label}: {} element(s) run past their parent inside inspector-header:\n{}",
            header_overflows.len(),
            header_overflows.join("\n")
        );
    }

    #[inline(never)]
    fn swfix5_check_demo_case(window: (f32, f32), tab: InspectorTab, artifacts: usize) {
        let mut st = inspector_state(tab);
        if artifacts > 0 {
            swfix5_seed_artifacts(&mut st, artifacts);
        } else if let Some(room) = st.app.active_room_mut() {
            room.artifacts.clear();
        }
        st.inspector_pane.set_width(INSPECTOR_MIN_WIDTH);
        let rt = run(st, window);
        let label = format!("SWFIX-5 demo window={window:?} tab={tab:?} art={artifacts}");
        assert_swfix5_strip_fits(&rt, window, artifacts > 0, &label);
    }

    #[inline(never)]
    fn swfix5_check_counted_case(
        window: (f32, f32),
        tab: InspectorTab,
        changes: usize,
        online: usize,
        running: usize,
        artifacts: usize,
    ) {
        let mut st = inspector_state(tab);
        swfix5_set_counts(&mut st, changes, online, running, artifacts);
        st.inspector_pane.set_width(INSPECTOR_MIN_WIDTH);
        let rt = run(st, window);
        let label = format!(
            "SWFIX-5 counted window={window:?} tab={tab:?} counts=({changes},{online},{running}) art={artifacts}"
        );
        assert_swfix5_strip_fits(&rt, window, artifacts > 0, &label);
    }

    /// CP-01: at the narrowest inspector width (280 pt), every tab and the artifacts trigger
    /// stay whole inside `inspector-tabs-strip` with >= 12 pt margin, for every active tab,
    /// across all window sizes used by L-026 plus 1440x900.
    #[test]
    fn swfix5_cp01_all_tabs_and_artifacts_fit_at_min_width_demo_counts() {
        for window in [(1280.0, 800.0), (1440.0, 900.0), (1100.0, 800.0)] {
            for &(tab, ..) in &SWFIX5_TABS {
                swfix5_check_demo_case(window, tab, 6);
            }
        }
        // Also verify with 0 artifacts at 1440x900 (no tab cut even when active tab is narrow/wide).
        for &(tab, ..) in &SWFIX5_TABS {
            swfix5_check_demo_case((1440.0, 900.0), tab, 0);
        }
    }

    /// CP-01: with Agents, Diff, and People counts of 1, 12, and 123 (plus artifacts), every
    /// tab and the artifacts trigger stay whole inside the strip with >= 12 pt margin at 280 pt.
    #[test]
    fn swfix5_cp01_all_tabs_and_artifacts_fit_with_large_counts() {
        // Test each counted tab at 1, 12, and 123 at 1440x900 (280 pt inspector) with artifacts.
        for (changes, online, running, artifacts) in
            [(1, 12, 123, 6), (12, 123, 1, 12), (123, 1, 12, 123)]
        {
            for tab in [
                InspectorTab::Changes,
                InspectorTab::People,
                InspectorTab::Subagents,
            ] {
                swfix5_check_counted_case(
                    (1440.0, 900.0),
                    tab,
                    changes,
                    online,
                    running,
                    artifacts,
                );
                swfix5_check_counted_case((1440.0, 900.0), tab, changes, online, running, 0);
            }
        }
        // Test every tab active with 3-digit counts across all L-026 window sizes + 1440x900.
        for window in [(1280.0, 800.0), (1440.0, 900.0), (1100.0, 800.0)] {
            for &(tab, ..) in &SWFIX5_TABS {
                swfix5_check_counted_case(window, tab, 123, 123, 123, 123);
            }
        }
    }

    #[inline(never)]
    fn swfix5_check_default_and_resize() {
        let mut st = inspector_state(InspectorTab::Subagents);
        swfix5_set_counts(&mut st, 3, 1, 1, 6);
        st.inspector_pane.set_width(460.0);
        let mut rt = run(st, (1440.0, 900.0));

        // At default width (460 pt), the active tab keeps its text label + count and the
        // artifacts trigger keeps its count badge (look unchanged at default width).
        assert_swfix5_strip_fits(&rt, (1440.0, 900.0), true, "SWFIX-5 default 460pt");
        let agents_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("insp-tab-Agents"))
            .expect("insp-tab-Agents at 460pt");
        assert_eq!(
            agents_el.accessible_name.as_deref(),
            Some("Agents 1"),
            "SWFIX-5: default 460 pt width must keep active tab label + count"
        );
        assert!(
            agents_el.rect[2] > 50.0,
            "SWFIX-5: default 460 pt width must render active tab label, got width {}",
            agents_el.rect[2]
        );

        // Live resize down to 280 pt must invalidate header memo and keep every tab + trigger whole.
        rt.update(|s, _| s.inspector_pane.set_width(INSPECTOR_MIN_WIDTH));
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        assert_swfix5_strip_fits(&rt, (1440.0, 900.0), true, "SWFIX-5 live resize 460->280pt");
        let strip_280 = rect_of(&rt, "inspector-tabs-strip");
        let design_280 = rect_of(&rt, "insp-tab-Design");
        let art_280 = rect_of(&rt, "insp-artifacts-trigger");
        println!(
            "SWFIX-5 280pt Agents(1) art=6: strip={strip_280:?} (right={:.2}) \
             insp-tab-Design={design_280:?} (right={:.2}, margin={:.2}) \
             insp-artifacts-trigger={art_280:?} (right={:.2}, margin={:.2})",
            strip_280[0] + strip_280[2],
            design_280[0] + design_280[2],
            (strip_280[0] + strip_280[2]) - (design_280[0] + design_280[2]),
            art_280[0] + art_280[2],
            (strip_280[0] + strip_280[2]) - (art_280[0] + art_280[2]),
        );

        // Resize back to 460 pt restores the active tab label.
        rt.update(|s, _| s.inspector_pane.set_width(460.0));
        for step in 8..12 {
            rt.frame(step as f64 * 0.5);
        }
        let agents_restored = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("insp-tab-Agents"))
            .expect("insp-tab-Agents restored at 460pt");
        assert!(
            agents_restored.rect[2] > 50.0,
            "SWFIX-5: resizing back to 460 pt must restore active tab label, got width {}",
            agents_restored.rect[2]
        );
    }

    /// CP-01: default width (460 pt) keeps the active tab label; live resize to 280 pt and back
    /// invalidates the header memo cleanly.
    #[test]
    fn swfix5_cp01_default_width_and_live_resize() {
        swfix5_check_default_and_resize();
    }

    fn new_person() -> PresencePerson {
        PresencePerson {
            id: "p-new".into(),
            name: "New Person".into(),
            role: String::new(),
            tabs: 1,
            typing: None,
            away: None,
        }
    }

    /// The memo version of `st` after `change`, for the active room.
    fn version_after(
        change: impl FnOnce(&mut DesktopState, ConversationId),
        version: impl Fn(&DesktopState, ConversationId) -> u64,
    ) -> u64 {
        let mut st = inspector_state(InspectorTab::Changes);
        let rid = st.app.active_session.expect("active session");
        change(&mut st, rid);
        version(&st, rid)
    }

    fn topbar(st: &DesktopState, rid: ConversationId) -> u64 {
        memo_versions::topbar_version(st, st.app.rooms.get(&rid).expect("room"), rid)
    }

    fn status(st: &DesktopState, rid: ConversationId) -> u64 {
        memo_versions::status_version(st, st.app.rooms.get(&rid))
    }

    #[test]
    fn x27_topbar_version_follows_what_the_bar_shows() {
        let v0 = version_after(|_, _| {}, topbar);
        assert_eq!(
            version_after(|_, _| {}, topbar),
            v0,
            "stable for the same state"
        );
        let branch = version_after(
            |st, rid| {
                st.app.rooms.get_mut(&rid).unwrap().branch =
                    Some(pp_protocol::types::BranchStatus::Branch {
                        branch: "feature/other-branch".into(),
                    });
            },
            topbar,
        );
        assert_ne!(branch, v0, "branch label");
        let presence = version_after(
            |st, rid| {
                st.app
                    .rooms
                    .get_mut(&rid)
                    .unwrap()
                    .presence
                    .push(new_person())
            },
            topbar,
        );
        assert_ne!(presence, v0, "presence count");
        let seen = |st: &mut DesktopState, rid: ConversationId| {
            st.app.seen_at.insert(rid, 1);
            if let Some(item) = st.app.sessions.iter_mut().find(|x| x.id == rid) {
                item.chat_at = None;
            }
        };
        let read = version_after(seen, topbar);
        let unread = version_after(
            |st, rid| {
                seen(st, rid);
                if let Some(item) = st.app.sessions.iter_mut().find(|x| x.id == rid) {
                    item.chat_at = Some(u64::MAX / 2);
                }
            },
            topbar,
        );
        assert_ne!(unread, read, "chat unread");
        let worktree = version_after(
            |st, rid| {
                st.app.rooms.get_mut(&rid).unwrap().header.worktree =
                    Some(pp_protocol::types::SessionWorktree {
                        path: None,
                        branch: "wt-branch".into(),
                        source: "pocket".into(),
                    });
            },
            topbar,
        );
        assert_ne!(worktree, v0, "worktree");
    }

    #[test]
    fn x27_rail_and_status_versions_follow_what_they_show() {
        let rail = |st: &DesktopState, _: ConversationId| memo_versions::rail_version(st);
        let rail0 = version_after(|_, _| {}, rail);
        let design = version_after(|st, _| st.app.inspector = InspectorTab::Design, rail);
        assert_ne!(design, rail0, "Design tab open");

        let s0 = version_after(|_, _| {}, status);
        let presence = version_after(
            |st, rid| {
                st.app
                    .rooms
                    .get_mut(&rid)
                    .unwrap()
                    .presence
                    .push(new_person())
            },
            status,
        );
        assert_ne!(presence, s0, "presence");
        let budget = version_after(
            |st, rid| st.app.rooms.get_mut(&rid).unwrap().header.spend.budget = Some(12.5),
            status,
        );
        assert_ne!(budget, s0, "budget");
        let at = |url: &'static str| {
            move |st: &mut DesktopState, _: ConversationId| {
                st.app.connection = pp_state::ConnectionStatus::Connected { url: url.into() };
            }
        };
        assert_ne!(
            version_after(at("http://10.0.0.9:1234"), status),
            version_after(at("http://10.0.0.7:1234"), status),
            "connection URL"
        );
    }

    #[inline(never)]
    fn a11y26_x328_check_search_focus() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.sidebar_search_edit.clear();
        st.sidebar_search_edit.focused = false;
        let v_unfocused = sidebar_memo_version(&st);
        st.sidebar_search_edit.focused = true;
        let v_focused = sidebar_memo_version(&st);
        st.sidebar_search_edit.focused = false;
        assert_ne!(
            v_unfocused, v_focused,
            "X-328: sidebar_memo_version must change when sidebar_search_edit.focused flips"
        );

        let mut rt =
            rune::Runtime::new(st, render_root, (1280.0, 800.0), rune::Env::new(true, 1.0));
        let mut clock = 0.0;
        for _ in 0..2 {
            rt.frame(clock);
            clock += 0.1;
        }
        assert!(
            !rt.state.sidebar_search_edit.focused,
            "X-328: search box starts unfocused"
        );

        // Programmatically focus the sidebar search input without changing its text.
        rt.update(|_, tx| {
            tx.focus_in("sidebar-search-input", "input", true);
        });
        for _ in 0..2 {
            clock += 0.1;
            rt.frame(clock);
        }
        assert!(
            rt.state.sidebar_search_edit.focused,
            "X-328: sidebar search focus must survive 2 frames with no text change"
        );
        assert_eq!(
            rt.presented_focus_key(),
            Some("input"),
            "X-328: Rune must keep presented focus on the search input across frames"
        );
    }

    #[test]
    fn a11y26_x328_search_focus_survives_without_text_change() {
        a11y26_x328_check_search_focus();
    }

    #[test]
    fn par6_p054_tiling_and_desktop_wallpaper_layout() {
        use tokio::sync::mpsc::unbounded_channel;

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        let (tx, mut rx) = unbounded_channel();
        st.cmd_tx = Some(tx);
        st.app.tiling = true;
        st.theme_id = "desktop".to_string();
        st.app.desktop_theme = Some(pp_protocol::types::DesktopTheme {
            name: "Omarchy".to_string(),
            colors: std::collections::HashMap::new(),
            wallpaper: true,
            stamp: "stamp-42".to_string(),
        });
        st.app.wallpaper = true;

        let mut rt =
            rune::Runtime::new(st, render_root, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);

        // Tiled layout starts nav-window at ROOT_PAD (8.0) and requests the wallpaper fetch.
        let nav_tiled = crate::text_flow::check::rect_of(&rt, "nav-window");
        assert!(
            (nav_tiled[0] - ROOT_PAD).abs() < 0.5,
            "tiled nav-window x must be ROOT_PAD, got {}",
            nav_tiled[0]
        );
        let mut cmds = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                crate::worker::BackendCommand::FetchThemeWallpaper { stamp } if stamp == "stamp-42"
            )),
            "desktop wallpaper enabled must request FetchThemeWallpaper, got {cmds:?}"
        );

        // Once decoded image is cached, desktop-wallpaper renders behind root-workspace.
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let img = cache.rgba(4, 4, vec![255; 64]);
        rt.update(|s, _| {
            s.decoded_images
                .insert("wallpaper:stamp-42".to_string(), img);
        });
        rt.frame(0.25);
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("desktop-wallpaper")),
            "decoded wallpaper must render desktop-wallpaper layer when tiled + desktop theme"
        );

        // Turning tiling off removes outer padding/gaps and hides desktop-wallpaper.
        rt.update(|s, _| {
            s.app.tiling = false;
        });
        rt.frame(0.5);
        let nav_flat = crate::text_flow::check::rect_of(&rt, "nav-window");
        assert!(
            nav_flat[0].abs() < 0.5 && nav_flat[1].abs() < 0.5,
            "untiled nav-window must sit flush at (0, 0), got {nav_flat:?}",
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("desktop-wallpaper")),
            "untiled mode must hide desktop-wallpaper"
        );
    }

    fn rects_intersect(a: [f32; 4], b: [f32; 4]) -> bool {
        a[0] < b[0] + b[2] && a[0] + a[2] > b[0] && a[1] < b[1] + b[3] && a[1] + a[3] > b[1]
    }

    fn render_root_macos(s: &DesktopState, cx: &mut Cx<DesktopState>) -> El {
        render_root_for_platform(s, cx, true)
    }

    fn render_root_non_macos(s: &DesktopState, cx: &mut Cx<DesktopState>) -> El {
        render_root_for_platform(s, cx, false)
    }

    #[test]
    fn mac_titlebar_band_resolves_platform_fullscreen_and_insets() {
        let mac_ltr = rune::ChromeInsets::new(68.0, 0.0, MAC_TITLEBAR_HEIGHT);
        let mac_rtl = rune::ChromeInsets::new(0.0, 76.0, MAC_TITLEBAR_HEIGHT);
        let leading_only = rune::ChromeInsets::new(68.0, 0.0, 0.0);
        let zero = rune::ChromeInsets::default();

        // Linux and Windows never reserve a custom titlebar band, even with non-zero insets.
        assert_eq!(mac_titlebar_band(false, false, zero), None);
        assert_eq!(mac_titlebar_band(false, false, mac_ltr), None);
        assert_eq!(mac_titlebar_band(false, true, mac_ltr), None);

        // macOS windowed reserves the reported band height and traffic-light leading/trailing insets.
        assert_eq!(
            mac_titlebar_band(true, false, mac_ltr),
            Some(MacTitlebarBand {
                height: MAC_TITLEBAR_HEIGHT,
                leading: 68.0,
                trailing: 0.0,
            })
        );
        assert_eq!(
            mac_titlebar_band(true, false, mac_rtl),
            Some(MacTitlebarBand {
                height: MAC_TITLEBAR_HEIGHT,
                leading: 0.0,
                trailing: 76.0,
            })
        );
        assert_eq!(
            mac_titlebar_band(true, false, leading_only),
            Some(MacTitlebarBand {
                height: MAC_TITLEBAR_HEIGHT,
                leading: 68.0,
                trailing: 0.0,
            })
        );

        // macOS full screen collapses the band even while Rune keeps Titlebar::height() in insets.
        assert_eq!(
            mac_titlebar_band(
                true,
                true,
                rune::ChromeInsets::new(0.0, 0.0, MAC_TITLEBAR_HEIGHT)
            ),
            None
        );
        assert_eq!(mac_titlebar_band(true, true, mac_ltr), None);

        // Zero insets (e.g., plain headless Runtime::new) leave the band collapsed.
        assert_eq!(mac_titlebar_band(true, false, zero), None);
    }

    #[test]
    fn a_long_title_and_the_session_tabs_leave_room_to_move_the_window() {
        for tabs in [false, true] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.sidebar_folded = true;
            st.app.show_session_tabs = tabs;
            st.app.rooms.get_mut(&101).unwrap().header.title = "A very long title ".repeat(30);
            let mut rt = Runtime::new(st, render_root_macos, (900.0, 700.0), Env::new(true, 1.0));
            rt.set_chrome_insets(rune::ChromeInsets::new(68.0, 0.0, MAC_TITLEBAR_HEIGHT));
            for step in 0..4 {
                rt.frame(step as f64 * 0.25);
            }
            let bar = rect_of(&rt, "topbar-row-101");
            let line = rect_of(&rt, "topbar-title-line-101");
            for y in [bar[1] + 3.0, bar[1] + bar[3] - 3.0] {
                let x = line[0] + line[2] + 4.0;
                rt.pointer_move(x, y);
                rt.pointer_down(x, y);
                rt.pointer_move(x + 12.0, y);
                assert_eq!(
                    rt.take_titlebar_action(),
                    Some(rune::TitlebarAction::Drag),
                    "tabs={tabs}: {x},{y}"
                );
                rt.pointer_up(x + 12.0, y);
            }
        }
    }

    #[test]
    fn mac_titlebar_clears_traffic_lights_drags_and_collapses_in_fullscreen() {
        let viewport = (1280.0, 800.0);
        let insets = rune::ChromeInsets::new(68.0, 0.0, MAC_TITLEBAR_HEIGHT);

        for tiled in [true, false] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.tiling = tiled;
            assert!(
                st.app.active_session.is_some(),
                "chat scene starts with an active session"
            );

            let mut rt = Runtime::new(st, render_root_macos, viewport, Env::new(true, 1.0));
            rt.set_chrome_insets(insets);
            for step in 0..4 {
                rt.frame(step as f64 * 0.25);
            }

            assert!(
                rt.duplicate_keys().is_empty(),
                "tiled={tiled}: duplicate keys: {:?}",
                rt.duplicate_keys()
            );

            let strip = pane_top(tiled) + topbar::BAR_H;
            let band = rect_of(&rt, "mac-titlebar-band");
            assert!(
                band[0].abs() < 0.5
                    && band[1].abs() < 0.5
                    && (band[2] - viewport.0).abs() < 0.5
                    && (band[3] - strip).abs() < 0.5,
                "tiled={tiled}: mac-titlebar-band must span the top {strip} pt, got {band:?}"
            );
            // The window buttons fit over the rail, on the middle line of the chat's top bar.
            let (x, y) = workspace_titlebar(tiled).traffic_lights_origin().unwrap();
            let bar = rect_of(&rt, "topbar-row-101");
            assert!((y + 7.0 - (bar[1] + bar[3] / 2.0)).abs() <= 1.0, "{y} {bar:?}");
            let rail = rect_of(&rt, "rail-under-window-buttons");
            let head = rect_of(&rt, "sidebar-sessions-header");
            assert!(x >= rail[0] && x + 60.0 <= rail[0] + rail[2], "{x} {rail:?} {head:?}");
            let traffic_lights = [x, y, 60.0, 14.0];

            let ws = rect_of(&rt, "root-workspace");
            assert!(
                ws[1].abs() < 0.5 && (ws[1] + ws[3] - viewport.1).abs() < 0.5,
                "tiled={tiled}: root-workspace {ws:?} must fill the window"
            );

            let brand = rect_of(&rt, "rail-brand-home");
            assert!(
                !rects_intersect(brand, traffic_lights),
                "tiled={tiled}: rail-brand-home {brand:?} must not intersect macOS traffic lights {traffic_lights:?}"
            );

            let main = rect_of(&rt, "main-pane");
            assert!(
                (main[1] - if tiled { ROOT_PAD } else { 0.0 }).abs() < 0.5
                    && main[1] + main[3] <= viewport.1 + 0.5,
                "tiled={tiled}: main-pane {main:?} must start at the top of the window"
            );

            let overflows: Vec<String> = horizontal_overflows(&rt)
                .into_iter()
                .filter(|o| o.within("root-workspace"))
                .map(|o| o.to_string())
                .collect();
            assert!(
                overflows.is_empty(),
                "tiled={tiled}: horizontal overflows under mac titlebar:\n{}",
                overflows.join("\n")
            );

            let titlebar_a11y: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|i| {
                    matches!(
                        i.key.as_deref(),
                        Some("mac-titlebar-band" | "root-window-frame" | "rail-brand-home")
                    )
                })
                .collect();
            assert!(
                titlebar_a11y.is_empty(),
                "tiled={tiled}: mac titlebar introduced a11y audit issues: {titlebar_a11y:?}"
            );

            // An empty place in the chat's top bar moves the window.
            let title = rect_of(&rt, "topbar-title-line-101");
            let drag_x = title[0] + title[2] - 20.0;
            let drag_y = bar[1] + bar[3] / 2.0;
            rt.pointer_move(drag_x, drag_y);
            rt.pointer_down(drag_x, drag_y);
            rt.pointer_move(drag_x + 12.0, drag_y);
            assert_eq!(
                rt.take_titlebar_action(),
                Some(rune::TitlebarAction::Drag),
                "tiled={tiled}: dragging mac-titlebar-band must request TitlebarAction::Drag"
            );
            rt.pointer_up(drag_x + 12.0, drag_y);
            // So does the sidebar's head, and the strip beside the window buttons.
            let head = rect_of(&rt, "sidebar-sessions-header");
            for (x, y) in [(head[0] + head[2] / 2.0, head[1] + 20.0), (4.0, 4.0)] {
                rt.pointer_move(x, y);
                rt.pointer_down(x, y);
                rt.pointer_move(x + 12.0, y);
                assert_eq!(
                    rt.take_titlebar_action(),
                    Some(rune::TitlebarAction::Drag),
                    "tiled={tiled}: {x},{y} must move the window"
                );
                rt.pointer_up(x + 12.0, y);
            }
            // The transcript does not.
            let (x, y) = (main[0] + main[2] / 2.0, main[1] + main[3] / 2.0);
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_move(x + 12.0, y);
            assert_eq!(rt.take_titlebar_action(), None, "tiled={tiled}: transcript");
            rt.pointer_up(x + 12.0, y);
            rt.frame(1.25);

            // Clicking the top-left brand logo below the band keeps its press and does not drag.
            let bx = brand[0] + brand[2] * 0.5;
            let by = brand[1] + brand[3] * 0.5;
            rt.pointer_move(bx, by);
            rt.pointer_down(bx, by);
            assert_eq!(
                rt.take_titlebar_action(),
                None,
                "tiled={tiled}: pressing rail-brand-home must not trigger window drag"
            );
            rt.pointer_up(bx, by);
            rt.frame(1.5);
            assert!(
                rt.state.app.active_session.is_none(),
                "tiled={tiled}: clicking rail-brand-home must still navigate Home"
            );

            // Entering full screen collapses the band even if Rune still reports Titlebar::height.
            rt.set_full_screen(true);
            rt.set_chrome_insets(rune::ChromeInsets::new(0.0, 0.0, MAC_TITLEBAR_HEIGHT));
            rt.frame(1.75);
            assert!(
                !has_key(&rt, "mac-titlebar-band"),
                "tiled={tiled}: mac-titlebar-band must collapse in full screen"
            );
            let ws_fs = rect_of(&rt, "root-workspace");
            assert!(
                ws_fs[1].abs() < 0.5 && (ws_fs[3] - viewport.1).abs() < 0.5,
                "tiled={tiled}: full-screen root-workspace {ws_fs:?} must reclaim full height"
            );

            // Leaving full screen restores the band and keeps the brand logo clear again.
            rt.set_full_screen(false);
            rt.set_chrome_insets(insets);
            rt.frame(2.0);
            assert!(
                has_key(&rt, "mac-titlebar-band"),
                "tiled={tiled}: leaving full screen must restore mac-titlebar-band"
            );
            let brand_after = rect_of(&rt, "rail-brand-home");
            assert!(
                brand_after == brand,
                "tiled={tiled}: after leaving full screen rail-brand-home {brand_after:?} must stay clear"
            );
        }

        // Non-macOS (Linux/Windows): layout is unchanged even if chrome insets are injected.
        for tiled in [true, false] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            st.app.tiling = tiled;
            let mut rt = Runtime::new(st, render_root_non_macos, viewport, Env::new(true, 1.0));
            rt.set_chrome_insets(insets);
            rt.frame(0.0);
            assert!(
                !has_key(&rt, "mac-titlebar-band"),
                "non-macOS tiled={tiled}: must never render mac-titlebar-band"
            );
            assert!(
                !has_key(&rt, "root-window-frame"),
                "non-macOS tiled={tiled}: must keep root-workspace unwrapped"
            );
            let ws = rect_of(&rt, "root-workspace");
            assert!(
                ws[1].abs() < 0.5 && (ws[3] - viewport.1).abs() < 0.5,
                "non-macOS tiled={tiled}: root-workspace {ws:?} must fill full window"
            );
            let nav = rect_of(&rt, "nav-window");
            let expected_y = if tiled { ROOT_PAD } else { 0.0 };
            assert!(
                (nav[1] - expected_y).abs() < 0.5,
                "non-macOS tiled={tiled}: nav-window y must stay {expected_y}, got {nav:?}"
            );
        }
    }
}
