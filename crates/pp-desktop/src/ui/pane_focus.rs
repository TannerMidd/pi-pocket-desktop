//! F6 / Shift+F6 workspace pane cycling (A11Y-24, X-322).
//!
//! Pane order: sidebar, transcript (or Home / workspace board), message box, inspector.
//! Hidden panes (folded sidebar, closed inspector, Home or missing-session view without a
//! message box) are skipped. When a modal, sheet, menu, or launcher is open, F6 does nothing.

use pp_state::{InspectorTab, RailDestination};
use rune::{Key, KeyEvent, Mods, Tx};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::ui::server_compat::{ServerFeature, server_feature_available};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Sidebar,
    Transcript,
    Composer,
    Inspector,
}

fn modal_or_menu_open(s: &DesktopState, tx: &Tx) -> bool {
    s.app.launcher_open
        || s.overlay.is_some()
        || s.app.active_modal.is_some()
        || s.topbar_more_menu.is_some()
        || s.session_index
            .as_deref()
            .is_some_and(|idx| idx.open_menu.is_some())
        || crate::ui::focus_in_workspace_modal(tx)
}

fn visible_panes(s: &DesktopState) -> Vec<Pane> {
    let mut panes = Vec::with_capacity(4);
    if !s.app.sidebar_folded {
        panes.push(Pane::Sidebar);
    }
    panes.push(Pane::Transcript);
    if s.workspace_board.is_none() && s.app.active_room().is_some_and(|r| r.missing.is_none()) {
        panes.push(Pane::Composer);
    }
    if s.app.inspector.is_open() {
        panes.push(Pane::Inspector);
    }
    panes
}

fn focused_pane(s: &DesktopState, tx: &Tx) -> Option<Pane> {
    tx.focused()?;
    // Check inspector first: in narrow windows (<= 1100 pt) the overlay inspector is pinned
    // inside `main-pane`.
    if s.app.inspector.is_open() && tx.focus_within("inspector-slot") {
        return Some(Pane::Inspector);
    }
    if tx.focus_within("composer-wrap") {
        return Some(Pane::Composer);
    }
    if !s.app.sidebar_folded
        && (tx.focus_within("sidebar-panel") || tx.focus_within("nav-window"))
    {
        return Some(Pane::Sidebar);
    }
    if tx.focus_within("single-transcript-col")
        || tx.focus_within("home-root")
        || tx.focus_within("main-pane")
    {
        return Some(Pane::Transcript);
    }
    None
}

fn next_pane(panes: &[Pane], current: Option<Pane>, backward: bool) -> Option<Pane> {
    if panes.is_empty() {
        return None;
    }
    if let Some(cur) = current
        && let Some(idx) = panes.iter().position(|&p| p == cur)
    {
        let next = if backward {
            (idx + panes.len() - 1) % panes.len()
        } else {
            (idx + 1) % panes.len()
        };
        return Some(panes[next]);
    }
    if panes.contains(&Pane::Transcript) {
        Some(Pane::Transcript)
    } else {
        Some(panes[0])
    }
}

fn home_first_action_key(s: &DesktopState) -> &'static str {
    let needs_provider =
        s.app.models.is_empty() && s.app.user.role.eq_ignore_ascii_case("owner");
    if needs_provider {
        return "home-act-sign-in-provider";
    }
    let can_start =
        !s.app.user.role.eq_ignore_ascii_case("viewer") && s.app.user.sessions.is_none();
    if can_start {
        "home-act-new"
    } else {
        "home-act-launcher"
    }
}

fn inspector_tab_key(s: &DesktopState) -> Option<&'static str> {
    match s.app.inspector {
        InspectorTab::Files => Some("insp-tab-Files"),
        InspectorTab::Changes => Some("insp-tab-Diff"),
        InspectorTab::People => Some("insp-tab-People"),
        InspectorTab::Peeks => Some("insp-tab-Peeks"),
        InspectorTab::Subagents | InspectorTab::Running => Some("insp-tab-Agents"),
        InspectorTab::Browser => Some("insp-tab-Web"),
        InspectorTab::Pip if server_feature_available(s, ServerFeature::AssistantMode) => {
            Some("insp-tab-PiP")
        }
        InspectorTab::Design if server_feature_available(s, ServerFeature::DesignStudio) => {
            Some("insp-tab-Design")
        }
        InspectorTab::Pip | InspectorTab::Design => Some("insp-tab-Files"),
        InspectorTab::None => None,
    }
}

fn focus_pane(s: &DesktopState, pane: Pane, tx: &mut Tx) {
    match pane {
        Pane::Sidebar => {
            if s.app.rail_dest == RailDestination::Sessions {
                tx.focus(format!("sidebar-tab-{}", s.app.sidebar_tab.label()), true);
            } else {
                tx.focus_next_in("sidebar-panel", true);
            }
        }
        Pane::Transcript => {
            if let Some(board) = s.workspace_board.as_ref() {
                let board_key = match board {
                    WorkspaceBoard::Subagents => "workspace-board-subagents".to_string(),
                    WorkspaceBoard::Running => "workspace-board-running".to_string(),
                    WorkspaceBoard::Family { root_id, .. } => {
                        format!("workspace-board-family-{root_id}")
                    }
                };
                tx.focus(board_key, true);
            } else if let Some(room) = s.app.active_room() {
                if room.missing.is_some() {
                    tx.focus("primary-missing-home-btn", true);
                } else {
                    tx.focus("primary-scroll", true);
                }
            } else {
                tx.focus(home_first_action_key(s), true);
            }
        }
        Pane::Composer => {
            tx.focus_in("composer-card", "input", true);
        }
        Pane::Inspector => {
            if let Some(key) = inspector_tab_key(s) {
                tx.focus(key, true);
                tx.scroll_into_view_in("inspector-tabs-strip", key);
            }
        }
    }
}

/// Handles `F6` (next pane) and `Shift+F6` (previous pane) in capture phase.
pub(crate) fn handle_pane_cycle_key(s: &DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key != Key::Function(6) {
        return false;
    }
    let backward = if ev.mods == Mods::NONE {
        false
    } else if ev.mods == Mods::SHIFT {
        true
    } else {
        return false;
    };
    if modal_or_menu_open(s, tx) {
        return false;
    }
    let panes = visible_panes(s);
    let current = focused_pane(s, tx);
    let Some(target) = next_pane(&panes, current, backward) else {
        return false;
    };
    focus_pane(s, target, tx);
    true
}

#[cfg(test)]
mod tests {
    use pp_state::{ActiveModal, InspectorTab, RailDestination, SidebarTab};
    use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

    use crate::app_state::{DesktopState, Overlay};
    use crate::build_app;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::ui::topbar::TopbarMoreMenu;
    use crate::worker::LaunchConfig;

    fn demo_cfg(scene: &str) -> LaunchConfig {
        LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some(scene.into()),
        }
    }

    fn step_frames(rt: &mut Runtime<DesktopState>, clock: &mut f64, n: usize) {
        for _ in 0..n {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn press_f6(rt: &mut Runtime<DesktopState>, shift: bool, clock: &mut f64) {
        rt.key(KeyEvent {
            key: Key::Function(6),
            mods: if shift { Mods::SHIFT } else { Mods::NONE },
        });
        step_frames(rt, clock, 3);
    }

    fn live(rt: &Runtime<DesktopState>, key: &str) -> Option<ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn focused_element(rt: &Runtime<DesktopState>) -> Option<ElementInfo> {
        rt.elements().into_iter().find(|e| !e.exiting && e.focused)
    }

    fn is_descendant_of_key(rt: &Runtime<DesktopState>, child_key: &str, ancestor_key: &str) -> bool {
        let all = rt.elements();
        let Some(mut cur) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(child_key))
        else {
            return false;
        };
        while let Some(parent) = all[cur].parent {
            if all[parent].key.as_deref() == Some(ancestor_key) {
                return true;
            }
            cur = parent;
        }
        false
    }

    fn path_has_segment(path: &str, seg: &str) -> bool {
        path.split('/').any(|part| part == seg)
    }

    fn text_inside_key(rt: &Runtime<DesktopState>, key: &str) -> String {
        let all = rt.elements();
        let Some(root_idx) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(key))
        else {
            return String::new();
        };
        let mut out = String::new();
        let mut stack = vec![root_idx];
        while let Some(idx) = stack.pop() {
            let el = &all[idx];
            if el.exiting {
                continue;
            }
            if let Some(t) = el.text.as_deref() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(t);
            }
            let mut children = Vec::new();
            for (ci, child) in all.iter().enumerate() {
                if !child.exiting && child.parent == Some(idx) {
                    children.push(ci);
                }
            }
            for ci in children.into_iter().rev() {
                stack.push(ci);
            }
        }
        out
    }

    fn assert_focused_tab_stop_with_ring(rt: &Runtime<DesktopState>, key: &str, step: &str) {
        assert_eq!(
            rt.presented_focus_key(),
            Some(key),
            "A11Y-24 ({step}): expected focus on `{key}`, got {:?}",
            rt.presented_focus_key()
        );
        let el = focused_element(rt)
            .unwrap_or_else(|| panic!("A11Y-24 ({step}): `{key}` must be focused in element tree"));
        assert_eq!(el.key.as_deref(), Some(key));
        assert!(
            el.focusable,
            "A11Y-24 ({step}): `{key}` must be a Tab stop (focusable)"
        );
        assert!(
            el.focus_visible,
            "A11Y-24 ({step}): `{key}` must show a keyboard focus ring"
        );
    }

    #[inline(never)]
    fn scenario_full_cycle_forward_and_back() {
        let mut rt =
            build_app(demo_cfg("chat")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.sidebar_folded = false;
            s.app.rail_dest = RailDestination::Sessions;
            s.app.sidebar_tab = SidebarTab::Recent;
            s.app.inspector = InspectorTab::Files;
        });
        step_frames(&mut rt, &mut clock, 4);

        // Start in the message box.
        rt.update(|_, tx| tx.focus_in("composer-card", "input", false));
        step_frames(&mut rt, &mut clock, 3);
        assert_eq!(rt.presented_focus_key(), Some("input"));
        assert!(rt.state.composer_edit.focused);

        // Forward F6: message box -> inspector -> sidebar -> transcript -> message box.
        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(&rt, "insp-tab-Files", "forward 1: composer -> inspector");
        assert!(!rt.state.composer_edit.focused);

        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "sidebar-tab-Recent",
            "forward 2: inspector -> sidebar",
        );

        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "primary-scroll",
            "forward 3: sidebar -> transcript",
        );

        press_f6(&mut rt, false, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("input"),
            "A11Y-24 (forward 4: transcript -> composer)"
        );
        assert!(rt.state.composer_edit.focused);

        // Backward Shift+F6: message box -> transcript -> sidebar -> inspector -> message box.
        press_f6(&mut rt, true, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "primary-scroll",
            "backward 1: composer -> transcript",
        );

        press_f6(&mut rt, true, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "sidebar-tab-Recent",
            "backward 2: transcript -> sidebar",
        );

        press_f6(&mut rt, true, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "insp-tab-Files",
            "backward 3: sidebar -> inspector",
        );

        press_f6(&mut rt, true, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("input"),
            "A11Y-24 (backward 4: inspector -> composer)"
        );
        assert!(rt.state.composer_edit.focused);

        // From nothing focused, F6 goes to transcript (`primary-scroll`).
        rt.update(|_, tx| tx.blur());
        step_frames(&mut rt, &mut clock, 3);
        assert_eq!(rt.presented_focus_key(), None);
        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(&rt, "primary-scroll", "no focus -> transcript");

        // From an inner element inside sidebar (a session row), F6 advances relative to sidebar.
        let row_key = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key)
            .find(|k| k.starts_with("sess-main-"))
            .expect("chat scene renders sidebar session rows");
        let focus_row = row_key.clone();
        rt.update(move |_, tx| tx.focus(focus_row, true));
        step_frames(&mut rt, &mut clock, 3);
        assert_eq!(rt.presented_focus_key(), Some(row_key.as_str()));

        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(&rt, "primary-scroll", "sidebar inner row -> transcript");
    }

    #[inline(never)]
    fn scenario_narrow_overlay_inspector_cycles() {
        // Below 1100 pt, the inspector renders in overlay mode pinned inside `main-pane`.
        let mut rt =
            build_app(demo_cfg("chat")).headless_runtime((960.0, 700.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.sidebar_folded = false;
            s.app.rail_dest = RailDestination::Sessions;
            s.app.sidebar_tab = SidebarTab::Priority;
            s.app.inspector = InspectorTab::Changes;
        });
        step_frames(&mut rt, &mut clock, 4);

        rt.update(|_, tx| tx.focus_in("composer-card", "input", false));
        step_frames(&mut rt, &mut clock, 3);

        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "insp-tab-Diff",
            "overlay inspector: composer -> inspector",
        );

        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "sidebar-tab-Priority",
            "overlay inspector: inspector -> sidebar",
        );
    }

    #[test]
    fn a11y24_f6_cycles_panes_forward_and_back() {
        scenario_full_cycle_forward_and_back();
        scenario_narrow_overlay_inspector_cycles();
    }

    #[inline(never)]
    fn scenario_inspector_closed_and_sidebar_folded() {
        let mut rt =
            build_app(demo_cfg("chat")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.sidebar_folded = false;
            s.app.rail_dest = RailDestination::Sessions;
            s.app.sidebar_tab = SidebarTab::Priority;
            s.app.inspector = InspectorTab::None;
        });
        step_frames(&mut rt, &mut clock, 4);

        // Inspector closed: cycle is sidebar -> transcript -> composer -> sidebar.
        rt.update(|_, tx| tx.focus_in("composer-card", "input", false));
        step_frames(&mut rt, &mut clock, 3);

        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "sidebar-tab-Priority",
            "no inspector: composer -> sidebar",
        );

        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "primary-scroll",
            "no inspector: sidebar -> transcript",
        );

        press_f6(&mut rt, false, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("input"));
        assert!(rt.state.composer_edit.focused);

        // Collapse sidebar too: cycle is only transcript <-> composer.
        rt.update(|s, _| {
            s.app.sidebar_folded = true;
        });
        step_frames(&mut rt, &mut clock, 4);
        rt.update(|_, tx| tx.focus_in("composer-card", "input", false));
        step_frames(&mut rt, &mut clock, 3);

        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "primary-scroll",
            "sidebar folded + no inspector: composer -> transcript",
        );

        press_f6(&mut rt, false, &mut clock);
        assert_eq!(rt.presented_focus_key(), Some("input"));
        assert!(rt.state.composer_edit.focused);

        press_f6(&mut rt, true, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "primary-scroll",
            "sidebar folded + no inspector: Shift+F6 composer -> transcript",
        );
    }

    #[inline(never)]
    fn scenario_home_has_no_composer() {
        let mut rt =
            build_app(demo_cfg("home")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.sidebar_folded = false;
            s.app.rail_dest = RailDestination::Sessions;
            s.app.sidebar_tab = SidebarTab::Recent;
            s.app.inspector = InspectorTab::None;
        });
        step_frames(&mut rt, &mut clock, 4);
        assert_eq!(rt.state.app.active_session, None);

        // With nothing focused on Home, F6 lands on Home's first action (`home-act-new`).
        rt.update(|_, tx| tx.blur());
        step_frames(&mut rt, &mut clock, 3);
        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "home-act-new",
            "Home: no focus -> Home first action",
        );

        // Next F6 goes straight to sidebar (skipping missing composer and closed inspector).
        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(&rt, "sidebar-tab-Recent", "Home: Home -> sidebar");

        // Next F6 wraps back to Home.
        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(&rt, "home-act-new", "Home: sidebar -> Home");

        // Shift+F6 goes back to sidebar and back to Home.
        press_f6(&mut rt, true, &mut clock);
        assert_focused_tab_stop_with_ring(&rt, "sidebar-tab-Recent", "Home: Shift+F6 -> sidebar");
        press_f6(&mut rt, true, &mut clock);
        assert_focused_tab_stop_with_ring(&rt, "home-act-new", "Home: Shift+F6 -> Home");
    }

    #[test]
    fn a11y24_f6_skips_hidden_panes() {
        scenario_inspector_closed_and_sidebar_folded();
        scenario_home_has_no_composer();
    }

    #[inline(never)]
    fn scenario_connect_modal_blocks_f6() {
        let mut rt =
            build_app(demo_cfg("chat")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.inspector = InspectorTab::Files;
            s.app.active_modal = Some(ActiveModal::Connect);
        });
        step_frames(&mut rt, &mut clock, 4);

        let before = focused_element(&rt).expect("Connect modal must hold keyboard focus");
        assert!(
            path_has_segment(&before.path, "connect-panel"),
            "Connect modal focus path `{}` must sit inside connect-panel",
            before.path
        );

        press_f6(&mut rt, false, &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
        let after_f6 = focused_element(&rt).expect("Connect modal must keep focus after F6");
        assert_eq!(
            after_f6.path, before.path,
            "A11Y-24: F6 must do nothing while Connect dialog is open"
        );

        press_f6(&mut rt, true, &mut clock);
        let after_shift_f6 =
            focused_element(&rt).expect("Connect modal must keep focus after Shift+F6");
        assert_eq!(
            after_shift_f6.path, before.path,
            "A11Y-24: Shift+F6 must do nothing while Connect dialog is open"
        );
    }

    #[inline(never)]
    fn scenario_launcher_overlay_and_menu_block_f6() {
        let mut rt =
            build_app(demo_cfg("chat")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.inspector = InspectorTab::Files;
            s.open_launcher("");
        });
        step_frames(&mut rt, &mut clock, 4);

        let before_launcher = focused_element(&rt).expect("Launcher must hold focus");
        assert!(
            path_has_segment(&before_launcher.path, "launcher-panel"),
            "Launcher focus path `{}` must sit inside launcher-panel",
            before_launcher.path
        );
        press_f6(&mut rt, false, &mut clock);
        assert!(rt.state.app.launcher_open);
        assert_eq!(
            focused_element(&rt).map(|e| e.path),
            Some(before_launcher.path),
            "A11Y-24: F6 must do nothing while launcher is open"
        );

        // Close launcher and open Shortcuts sheet overlay.
        rt.update(|s, _| {
            s.close_launcher(false);
            s.open_overlay(Overlay::Shortcuts);
        });
        step_frames(&mut rt, &mut clock, 4);
        let before_sheet = focused_element(&rt).expect("Shortcuts sheet must hold focus");
        assert!(
            path_has_segment(&before_sheet.path, "shortcuts-panel"),
            "Shortcuts focus path `{}` must sit inside shortcuts-panel",
            before_sheet.path
        );
        press_f6(&mut rt, false, &mut clock);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Shortcuts));
        assert_eq!(
            focused_element(&rt).map(|e| e.path),
            Some(before_sheet.path),
            "A11Y-24: F6 must do nothing while a sheet overlay is open"
        );

        // Close sheet and open SessionActions menu.
        let cid = rt.state.app.active_session.expect("chat scene session");
        rt.update(move |s, _| {
            s.open_overlay(Overlay::SessionActions { session_id: cid });
        });
        step_frames(&mut rt, &mut clock, 4);
        let before_menu = focused_element(&rt).expect("SessionActions menu must hold focus");
        assert!(
            path_has_segment(&before_menu.path, "session-actions-panel"),
            "SessionActions focus path `{}` must sit inside session-actions-panel",
            before_menu.path
        );
        press_f6(&mut rt, false, &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::SessionActions { session_id: cid })
        );
        assert_eq!(
            focused_element(&rt).map(|e| e.path),
            Some(before_menu.path),
            "A11Y-24: F6 must do nothing while a session menu is open"
        );
    }

    #[inline(never)]
    fn scenario_topbar_more_menu_blocks_f6() {
        let mut rt =
            build_app(demo_cfg("chat")).headless_runtime((860.0, 600.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.sidebar_folded = false;
            s.app.inspector = InspectorTab::None;
            crate::ui::topbar::turn_on_every_button(s);
        });
        step_frames(&mut rt, &mut clock, 4);

        let cid = rt.state.app.active_session.expect("chat scene session");
        let more_btn = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key)
            .find(|k| k.starts_with("topbar-more-"))
            .expect("narrow chat topbar renders More button");
        rt.update(move |s, _| {
            s.topbar_more_menu = Some(TopbarMoreMenu {
                room_id: cid,
                anchor_key: more_btn.clone(),
            });
        });
        step_frames(&mut rt, &mut clock, 4);

        let before = focused_element(&rt).expect("Topbar More menu must hold focus");
        let menu_key = format!("topbar-more-menu-{cid}");
        assert!(
            path_has_segment(&before.path, &menu_key),
            "Topbar More focus path `{}` must sit inside `{menu_key}`",
            before.path
        );
        press_f6(&mut rt, false, &mut clock);
        assert!(rt.state.topbar_more_menu.is_some());
        assert_eq!(
            focused_element(&rt).map(|e| e.path),
            Some(before.path),
            "A11Y-24: F6 must do nothing while Topbar More menu is open"
        );
    }

    #[test]
    fn a11y24_f6_does_nothing_in_a_modal() {
        scenario_connect_modal_blocks_f6();
        scenario_launcher_overlay_and_menu_block_f6();
        scenario_topbar_more_menu_blocks_f6();
    }

    #[inline(never)]
    fn scenario_f6_types_nothing() {
        let mut rt =
            build_app(demo_cfg("chat")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.inspector = InspectorTab::Files;
            s.composer_edit.replace_text("keep this draft intact");
        });
        step_frames(&mut rt, &mut clock, 4);

        rt.update(|_, tx| tx.focus_in("composer-card", "input", false));
        step_frames(&mut rt, &mut clock, 3);
        assert!(rt.state.composer_edit.focused);

        press_f6(&mut rt, false, &mut clock);
        assert_eq!(
            rt.state.composer_edit.text, "keep this draft intact",
            "A11Y-24: F6 in message box must not type or alter the draft"
        );
        assert_eq!(
            rt.presented_focus_key(),
            Some("insp-tab-Files"),
            "A11Y-24: F6 in message box must move focus to inspector"
        );
        assert!(!rt.state.composer_edit.focused);

        press_f6(&mut rt, true, &mut clock);
        assert_eq!(
            rt.state.composer_edit.text, "keep this draft intact",
            "A11Y-24: Shift+F6 back to message box must keep the draft unchanged"
        );
        assert_eq!(rt.presented_focus_key(), Some("input"));
        assert!(rt.state.composer_edit.focused);
    }

    #[test]
    fn a11y24_f6_types_nothing() {
        scenario_f6_types_nothing();
    }

    #[inline(never)]
    fn scenario_shortcuts_sheet_lists_f6(vp: (f32, f32), label: &str) {
        let mut rt = build_app(demo_cfg("chat")).headless_runtime(vp, Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| s.open_overlay(Overlay::Shortcuts));
        step_frames(&mut rt, &mut clock, 4);

        assert!(
            live(&rt, "shortcut-row-cycle-panes").is_some(),
            "A11Y-24 ({label}): Shortcuts sheet must render shortcut-row-cycle-panes"
        );
        assert!(
            is_descendant_of_key(&rt, "shortcut-row-cycle-panes", "shortcuts-group-Panels"),
            "A11Y-24 ({label}): F6 row must live inside the Panels group"
        );
        let row_text = text_inside_key(&rt, "shortcut-row-cycle-panes");
        assert!(
            row_text.contains("F6") && row_text.contains("Shift F6"),
            "A11Y-24 ({label}): F6 row must list F6 and Shift F6; got `{row_text}`"
        );
        assert!(
            row_text.contains("Next or previous pane"),
            "A11Y-24 ({label}): F6 row must describe pane cycling; got `{row_text}`"
        );
        assert!(rt.duplicate_keys().is_empty());
        assert_no_horizontal_overflow(&rt, "shortcuts-panel", label);
    }

    #[test]
    fn a11y24_shortcuts_sheet_lists_f6() {
        scenario_shortcuts_sheet_lists_f6((1280.0, 800.0), "a11y24-shortcuts-1280");
        scenario_shortcuts_sheet_lists_f6((860.0, 560.0), "a11y24-shortcuts-860");
    }

    #[inline(never)]
    fn scenario_count_keys_from_composer_to_file_tree() {
        let mut rt =
            build_app(demo_cfg("chat")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        let cid = rt
            .state
            .app
            .active_session
            .expect("chat scene has active session");
        rt.update(move |s, _| {
            s.app.inspector = InspectorTab::Files;
            if let Some(room) = s.app.rooms.get_mut(&cid) {
                room.files = vec![
                    "Cargo.toml".into(),
                    "docs/a.md".into(),
                    "src/app.rs".into(),
                    "src/ui/panel.rs".into(),
                ];
                room.changes = None;
                room.selected_file_path = None;
                room.selected_file_view = None;
                room.artifacts.clear();
            }
        });
        step_frames(&mut rt, &mut clock, 4);

        // Start in message box.
        rt.update(|_, tx| tx.focus_in("composer-card", "input", false));
        step_frames(&mut rt, &mut clock, 3);
        assert_eq!(rt.presented_focus_key(), Some("input"));

        // 1 press of F6 jumps straight to the inspector tab strip.
        press_f6(&mut rt, false, &mut clock);
        assert_focused_tab_stop_with_ring(
            &rt,
            "insp-tab-Files",
            "composer -> inspector before Tab to file tree",
        );

        let mut tabs = 0usize;
        let mut reached = false;
        for _ in 0..40 {
            tabs += 1;
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("files-dir-docs") {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "A11Y-24: Tab from inspector tab must reach `files-dir-docs` (stopped at {:?} after {tabs} Tabs)",
            rt.presented_focus_key()
        );
        let total = 1 + tabs;
        eprintln!(
            "a11y24: key presses from message box to inspector file tree: {total} (1 F6 + {tabs} Tab)"
        );
        assert!(
            total < 25,
            "A11Y-24: F6 + Tab to file tree should be far below 81 (got {total})"
        );
    }

    #[test]
    fn a11y24_f6_reaches_inspector_file_tree_count() {
        scenario_count_keys_from_composer_to_file_tree();
    }
}
