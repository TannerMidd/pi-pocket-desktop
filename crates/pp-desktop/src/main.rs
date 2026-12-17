mod app_state;
mod qr;
mod theme_kit;
mod ui;
mod worker;

use std::sync::{Arc, mpsc};

use pp_protocol::types::ConversationId;
use pp_state::{
    ActivityItem, AppAction, InspectorTab, TranscriptSegment, build_transcript_segments,
};
use rune::{App, AppHandle, AppSpec, Key, KeyEvent, Tx, Waker};
use tokio::sync::mpsc as tokio_mpsc;

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
use crate::worker::{BackendCommand, BackendEvent, LaunchConfig};

fn poll(s: &mut DesktopState, now: f64, tx: &mut Tx) -> bool {
    s.now_secs = now;
    let mut changed = s.drain_events();
    if s.tick_notices(now, tx) {
        changed = true;
    }

    if let Some(eid) = s.scroll_to_entry_id.take() {
        let mut target_key = format!("primary-entry-{eid}");
        if let Some(room) = s.app.active_room() {
            let segments = build_transcript_segments(room);
            let total_segments = segments.len();
            if let Some(seg_idx) = segments.iter().position(|seg| match seg {
                TranscriptSegment::Entry(entry) => entry.id() == eid,
                TranscriptSegment::ActivityGroup { .. } => false,
            }) {
                let from_end = total_segments - seg_idx;
                if from_end > s.transcript_limit {
                    s.transcript_limit = from_end.saturating_add(10);
                }
            } else if let Some((seg_idx, group_id)) =
                segments.iter().enumerate().find_map(|(idx, seg)| {
                    let TranscriptSegment::ActivityGroup { id, items, .. } = seg else {
                        return None;
                    };
                    let contains = items.iter().any(|item| match item {
                        ActivityItem::Thinking { entry_id, .. } => *entry_id == eid,
                        ActivityItem::Tool {
                            entry_id, result, ..
                        } => *entry_id == eid || result.is_some_and(|r| r.id() == eid),
                        ActivityItem::OrphanToolResult { entry } => entry.id() == eid,
                    });
                    contains.then(|| (idx, id.clone()))
                })
            {
                let from_end = total_segments - seg_idx;
                if from_end > s.transcript_limit {
                    s.transcript_limit = from_end.saturating_add(10);
                }
                target_key = format!("primary-seg-grp-{group_id}");
            } else if let Some(order_idx) = room.order.iter().position(|&id| id == eid) {
                let from_end = room.order.len() - order_idx;
                if from_end > s.transcript_limit {
                    s.transcript_limit = from_end.saturating_add(10);
                }
            }
        }
        tx.release_stick_bottom("primary-scroll");
        tx.scroll_center(target_key);
        changed = true;
    }

    changed
}

fn is_cmd(ev: &KeyEvent, ch: char) -> bool {
    if ev.is_command(ch) {
        return true;
    }
    let primary_or_ctrl = ev.mods.primary() || ev.mods.ctrl;
    if !primary_or_ctrl {
        return false;
    }
    if let Key::Text(c) = &ev.key {
        let lower = ch.to_ascii_lowercase();
        if c.len() == 1 {
            let b = c.as_bytes()[0];
            if (b as char).to_ascii_lowercase() == lower {
                return true;
            }
            if lower.is_ascii_lowercase() && b == (lower as u8 - b'a' + 1) {
                return true;
            }
        }
    }
    false
}

fn subagents_board_ids(s: &DesktopState) -> Vec<ConversationId> {
    let mut ids = Vec::new();
    for entry in &s.app.subagents_board {
        let sub_id = if entry.conversation_id != 0 {
            entry.conversation_id
        } else {
            entry.id
        };
        if !ids.contains(&sub_id) {
            ids.push(sub_id);
        }
    }
    ids
}

fn step_diff_selection(s: &mut DesktopState, delta: isize) -> bool {
    let Some(cid) = s.app.active_session else {
        return false;
    };
    let (len, current_idx) = {
        let Some(room) = s.app.rooms.get(&cid) else {
            return false;
        };
        let Some(changes) = room.changes.as_ref() else {
            return false;
        };
        if changes.files.is_empty() {
            return false;
        }
        let cur = room
            .selected_diff_path
            .as_deref()
            .and_then(|sel| changes.files.iter().position(|f| f.path == sel))
            .unwrap_or_else(|| s.diff_selected_idx.min(changes.files.len() - 1));
        (changes.files.len(), cur)
    };

    let next_idx = if delta > 0 {
        (current_idx + 1).min(len - 1)
    } else {
        current_idx.saturating_sub(1)
    };

    let target_path = s
        .app
        .rooms
        .get(&cid)
        .and_then(|r| r.changes.as_ref())
        .and_then(|c| c.files.get(next_idx))
        .map(|f| f.path.clone());

    let Some(path) = target_path else {
        return false;
    };
    s.diff_selected_idx = next_idx;
    if let Some(room) = s.app.rooms.get_mut(&cid) {
        room.selected_diff_path = Some(path.clone());
    }
    s.dispatch(AppAction::LoadDiff { id: cid, path });
    s.sync_diff_state();
    s.diff_state.set_wrap(s.diff_wrap);
    true
}

fn toggle_selected_diff_viewed(s: &mut DesktopState) -> bool {
    let Some(cid) = s.app.active_session else {
        return false;
    };
    let selected_path = s.app.rooms.get(&cid).and_then(|room| {
        let changes = room.changes.as_ref()?;
        if changes.files.is_empty() {
            return None;
        }
        room.selected_diff_path
            .clone()
            .filter(|p| changes.files.iter().any(|f| f.path == *p))
            .or_else(|| {
                changes
                    .files
                    .get(s.diff_selected_idx.min(changes.files.len() - 1))
                    .map(|f| f.path.clone())
            })
    });
    let Some(path) = selected_path else {
        return false;
    };
    let viewed_key = format!("{cid}:{path}");
    if !s.app.viewed_diffs.remove(&viewed_key) {
        s.app.viewed_diffs.insert(viewed_key);
    }
    s.save_prefs();
    true
}

fn on_key_capture(s: &mut DesktopState, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    // Ctrl+K / Cmd+K: Command Palette / Launcher (fires even while composer is focused)
    if is_cmd(ev, 'k') {
        if s.app.launcher_open {
            s.close_launcher(false);
        } else {
            s.open_launcher("");
        }
        return true;
    }

    // Ctrl+B / Cmd+B: Fold / Unfold Sidebar
    if is_cmd(ev, 'b') {
        s.run_named_action("toggle-sidebar");
        return true;
    }

    // Ctrl+\ / Cmd+\: Toggle Split Workspace Pane
    if is_cmd(ev, '\\') {
        s.toggle_split_pane();
        return true;
    }

    // Ctrl+F / Cmd+F: In-Transcript Find (when a session is open)
    if is_cmd(ev, 'f') && s.app.active_session.is_some() {
        s.open_find("");
        return true;
    }

    // Ctrl+M / Cmd+M: Model Picker
    if is_cmd(ev, 'm') {
        s.open_overlay(Overlay::ModelPicker);
        return true;
    }

    // Ctrl+/ / Cmd+/: Keyboard Shortcuts
    if is_cmd(ev, '/') {
        s.open_overlay(Overlay::Shortcuts);
        return true;
    }

    // Ctrl+R / Cmd+R: History Search (when in a session)
    if is_cmd(ev, 'r') && s.app.active_session.is_some() {
        s.open_overlay(Overlay::HistorySearch);
        return true;
    }

    // Ctrl+N / Cmd+N: New Session
    if is_cmd(ev, 'n') {
        s.run_named_action("new-session");
        return true;
    }

    false
}

fn on_key(s: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mod_key = ev.mods.primary() || ev.mods.ctrl || matches!(ev.key, Key::Command(_));

    if on_key_capture(s, ev, tx) {
        return true;
    }

    // Alt shortcuts (session jumping, panels, thinking toggle)
    if ev.mods.alt && !mod_key {
        match &ev.key {
            Key::Text(c) if c.len() == 1 && c.as_bytes()[0].is_ascii_digit() => {
                let d = (c.as_bytes()[0] - b'0') as usize;
                if (1..=9).contains(&d) {
                    let ordered = s.app.ordered_sessions_for_shortcuts();
                    if let Some(sess) = ordered.get(d - 1) {
                        let id = sess.id;
                        s.select_session(id);
                        return true;
                    }
                }
            }
            Key::Text(c) if c.eq_ignore_ascii_case("n") => {
                s.run_named_action("new-session");
                return true;
            }
            Key::Text(c) if c.eq_ignore_ascii_case("e") => {
                s.open_inspector(InspectorTab::Changes);
                return true;
            }
            Key::Text(c) if c.eq_ignore_ascii_case("p") => {
                s.open_inspector(InspectorTab::Peeks);
                return true;
            }
            Key::Text(c) if c.eq_ignore_ascii_case("b") => {
                s.open_inspector(InspectorTab::Browser);
                return true;
            }
            Key::Text(c) if c.eq_ignore_ascii_case("a") => {
                s.open_inspector(InspectorTab::Pip);
                return true;
            }
            Key::Text(c) if c.eq_ignore_ascii_case("t") => {
                s.run_named_action("toggle-thinking");
                return true;
            }
            Key::Up => {
                let ordered = s.app.ordered_sessions_for_shortcuts();
                if let Some(active) = s.app.active_session
                    && let Some(pos) = ordered.iter().position(|x| x.id == active)
                    && pos > 0
                {
                    let id = ordered[pos - 1].id;
                    s.select_session(id);
                    return true;
                }
            }
            Key::Down => {
                let ordered = s.app.ordered_sessions_for_shortcuts();
                if let Some(active) = s.app.active_session
                    && let Some(pos) = ordered.iter().position(|x| x.id == active)
                    && pos + 1 < ordered.len()
                {
                    let id = ordered[pos + 1].id;
                    s.select_session(id);
                    return true;
                }
            }
            _ => {}
        }
    }

    // Escape: close launcher -> overlay -> modal -> workspace board -> multi_selected -> double-Esc abort -> inspector
    if matches!(ev.key, Key::Escape) {
        if s.app.launcher_open {
            s.close_launcher(false);
            return true;
        }
        if let Some(ov) = s.overlay.take() {
            if matches!(ov, Overlay::AgyRunView) {
                s.agy_stop_armed = false;
                s.send_command(BackendCommand::StopAgyPolling);
            }
            return true;
        }
        if s.app.active_modal.is_some() {
            s.app.active_modal = None;
            s.app.preview_palette_index = None;
            return true;
        }
        if s.workspace_board.is_some() {
            s.close_workspace_board();
            return true;
        }
        if !s.app.multi_selected.is_empty() {
            s.app.multi_selected.clear();
            return true;
        }
        if let Some(id) = s.app.active_session
            && s.app.active_room().is_some_and(|r| r.is_busy())
        {
            if let Some(prev) = s.app.esc_pressed_at
                && (s.now_secs - prev).abs() <= 1.5
            {
                s.app.esc_pressed_at = None;
                s.dispatch(AppAction::Abort(id));
            } else {
                s.app.esc_pressed_at = Some(s.now_secs);
                s.app.push_notice("info", "Press Esc again to stop Pi");
            }
            return true;
        }
        if s.app.inspector.is_open() {
            let cur = s.app.inspector;
            s.open_inspector(cur);
            return true;
        }
    }

    // Launcher arrow navigation fallback (when search input isn't focused)
    if s.app.launcher_open && !mod_key && !ev.mods.alt && !ev.mods.ctrl {
        match ev.key {
            Key::Down => {
                s.app.launcher_selected = s.app.launcher_selected.saturating_add(1);
                return true;
            }
            Key::Up => {
                s.app.launcher_selected = s.app.launcher_selected.saturating_sub(1);
                return true;
            }
            _ => {}
        }
    }

    // Find arrow navigation fallback (when search input isn't focused)
    if s.overlay == Some(Overlay::Find) && !mod_key && !ev.mods.alt && !ev.mods.ctrl {
        match ev.key {
            Key::Down => {
                s.find_selected_idx = s.find_selected_idx.saturating_add(1);
                return true;
            }
            Key::Up => {
                s.find_selected_idx = s.find_selected_idx.saturating_sub(1);
                return true;
            }
            _ => {}
        }
    }

    // Subagents Board arrow navigation & Enter to open
    if s.workspace_board == Some(WorkspaceBoard::Subagents)
        && !tx.text_focused()
        && !mod_key
        && !ev.mods.alt
        && !ev.mods.ctrl
        && !s.app.launcher_open
        && s.overlay.is_none()
        && s.app.active_modal.is_none()
    {
        match ev.key {
            Key::Down | Key::Right => {
                let ids = subagents_board_ids(s);
                if !ids.is_empty() {
                    let next = match s
                        .subagents_board_selected
                        .and_then(|cur| ids.iter().position(|&id| id == cur))
                    {
                        Some(pos) => ids[(pos + 1) % ids.len()],
                        None => ids[0],
                    };
                    s.subagents_board_selected = Some(next);
                    return true;
                }
            }
            Key::Up | Key::Left => {
                let ids = subagents_board_ids(s);
                if !ids.is_empty() {
                    let prev = match s
                        .subagents_board_selected
                        .and_then(|cur| ids.iter().position(|&id| id == cur))
                    {
                        Some(0) => ids[ids.len() - 1],
                        Some(pos) => ids[pos - 1],
                        None => ids[ids.len() - 1],
                    };
                    s.subagents_board_selected = Some(prev);
                    return true;
                }
            }
            Key::Enter => {
                if let Some(cid) = s.subagents_board_selected {
                    s.open_subagent(cid);
                    s.close_workspace_board();
                    return true;
                }
            }
            _ => {}
        }
    }

    // Diff Review keyboard shortcuts (`j`/`k` next/prev file, `v` viewed, `w` wrap)
    if s.app.inspector == InspectorTab::Changes
        && !tx.text_focused()
        && !mod_key
        && !ev.mods.alt
        && !ev.mods.ctrl
        && s.overlay.is_none()
        && s.app.active_modal.is_none()
        && !s.app.launcher_open
        && s.workspace_board.is_none()
        && let Key::Text(c) = &ev.key
    {
        match c.as_str() {
            "j" => {
                if step_diff_selection(s, 1) {
                    return true;
                }
            }
            "k" => {
                if step_diff_selection(s, -1) {
                    return true;
                }
            }
            "v" => {
                if toggle_selected_diff_viewed(s) {
                    return true;
                }
            }
            "w" => {
                s.diff_wrap = !s.diff_wrap;
                s.diff_state.set_wrap(s.diff_wrap);
                return true;
            }
            _ => {}
        }
    }

    // `1`..`5` on Home (when no conversation, overlay, modal, launcher, or workspace board is open)
    if !mod_key
        && !ev.mods.alt
        && !ev.mods.ctrl
        && !tx.text_focused()
        && s.app.active_session.is_none()
        && s.overlay.is_none()
        && s.app.active_modal.is_none()
        && !s.app.launcher_open
        && s.workspace_board.is_none()
        && let Key::Text(c) = &ev.key
        && c.len() == 1
    {
        let b = c.as_bytes()[0];
        if (b'1'..=b'5').contains(&b) {
            let idx = (b - b'1') as usize;
            let ordered = s.app.ordered_sessions_for_shortcuts();
            if let Some(sess) = ordered.get(idx) {
                let id = sess.id;
                s.select_session(id);
                return true;
            }
        }
    }

    // `?` opens Shortcuts modal when no modal/overlay/launcher is active
    if !mod_key
        && !ev.mods.alt
        && !tx.text_focused()
        && matches!(&ev.key, Key::Text(c) if c == "?")
        && !s.app.launcher_open
        && s.overlay.is_none()
        && s.app.active_modal.is_none()
    {
        s.open_overlay(Overlay::Shortcuts);
        return true;
    }

    false
}

fn scene_home(s: &mut DesktopState) {
    s.apply_scene("home");
}
fn scene_chat(s: &mut DesktopState) {
    s.apply_scene("chat");
}
fn scene_diff(s: &mut DesktopState) {
    s.apply_scene("diff");
}
fn scene_people(s: &mut DesktopState) {
    s.apply_scene("people");
}
fn scene_launcher(s: &mut DesktopState) {
    s.apply_scene("launcher");
}
fn scene_split(s: &mut DesktopState) {
    s.apply_scene("split");
}
fn scene_lantern(s: &mut DesktopState) {
    s.apply_scene("lantern");
}
fn scene_light(s: &mut DesktopState) {
    s.apply_scene("light");
}
fn scene_tools(s: &mut DesktopState) {
    s.apply_scene("tools");
}
fn scene_connect(s: &mut DesktopState) {
    s.apply_scene("connect");
}
fn scene_appearance(s: &mut DesktopState) {
    s.apply_scene("appearance");
}
fn scene_stress(s: &mut DesktopState) {
    s.apply_scene("stress");
}
fn scene_boards(s: &mut DesktopState) {
    s.apply_scene("boards");
}
fn scene_ask(s: &mut DesktopState) {
    s.apply_scene("ask");
}

pub fn build_app(cfg: LaunchConfig) -> App<DesktopState> {
    let (ev_tx, ev_rx) = mpsc::channel::<BackendEvent>();
    let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();

    let spec = AppSpec {
        min_size: Some((860.0, 560.0)),
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: &[
            ("home", scene_home),
            ("chat", scene_chat),
            ("diff", scene_diff),
            ("people", scene_people),
            ("launcher", scene_launcher),
            ("split", scene_split),
            ("lantern", scene_lantern),
            ("light", scene_light),
            ("tools", scene_tools),
            ("connect", scene_connect),
            ("appearance", scene_appearance),
            ("stress", scene_stress),
            ("boards", scene_boards),
            ("ask", scene_ask),
        ],
        ..AppSpec::without_init("Pi Pocket", (1440.0, 900.0), ui::render_root)
    };

    let app = App::new(spec);
    let handle: AppHandle<DesktopState> = app.handle();
    let wake_handle = handle.clone();
    let demo_scene = cfg.demo_scene.clone();
    let tab_id = uuid::Uuid::new_v4().to_string();
    let tab_id_for_state = tab_id.clone();

    let mut cmd_rx_opt = Some(cmd_rx);

    app.on_key_capture(on_key_capture)
        .init(move || {
        let is_demo = demo_scene.is_some();
        let mut st = DesktopState::new_with_demo(Some(cmd_tx.clone()), Some(ev_rx), is_demo);
        let waker: Waker = Arc::new(move || wake_handle.wake());
        st.init_image_cache(waker);
        st.app.tab_id = tab_id_for_state.clone();
        if let Some(ref sc) = demo_scene {
            st.apply_scene(sc);
        } else if st.theme_id == "desktop" {
            st.send_command(BackendCommand::SetDesktopThemePolling { enabled: true });
        }
        st
    })
    .on_ready(move |_win| {
        if cfg.demo_scene.is_some() {
            return;
        }
        if let Some(rx) = cmd_rx_opt.take() {
            worker::spawn_backend_worker(
                cfg.clone(),
                tab_id.clone(),
                handle.clone(),
                ev_tx.clone(),
                rx,
            );
        }
    })
}

fn main() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    let cfg = LaunchConfig::from_env_and_args();
    build_app(cfg).run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Env;

    fn test_cfg() -> LaunchConfig {
        LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: std::path::PathBuf::from("/mnt/games/Development/pi-pocket"),
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        }
    }

    #[test]
    fn all_scenes_render_without_duplicate_keys() {
        for scene in [
            "home",
            "chat",
            "diff",
            "people",
            "launcher",
            "split",
            "lantern",
            "light",
            "tools",
            "connect",
            "appearance",
            "boards",
            "ask",
        ] {
            let mut cfg = test_cfg();
            cfg.demo_scene = Some(scene.into());
            let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
            rt.frame(0.0);
            let dupes = rt.duplicate_keys();
            assert!(
                dupes.is_empty(),
                "scene `{scene}` produced duplicate keys: {dupes:?}"
            );
        }
    }

    #[test]
    fn keyboard_shortcuts_drive_overlays_escape_and_home_digits() {
        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // Real Linux/Wayland Ctrl+K sends Key::Command('k') — verify toggle open & close!
        rt.key(KeyEvent {
            key: Key::Command('k'),
            mods: rune::Mods::CTRL,
        });
        rt.frame(0.008);
        assert!(rt.state.app.launcher_open, "Ctrl+K must open launcher");
        rt.key(KeyEvent {
            key: Key::Command('k'),
            mods: rune::Mods::CTRL,
        });
        rt.frame(0.012);
        assert!(!rt.state.app.launcher_open, "Ctrl+K again must close launcher");

        // Mod+F opens Overlay::Find in active session (both Key::Command and Key::Text)
        rt.key(KeyEvent {
            key: Key::Command('f'),
            mods: rune::Mods::CTRL,
        });
        rt.frame(0.016);
        assert_eq!(rt.state.overlay, Some(Overlay::Find));

        // Escape closes Overlay::Find
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::NONE,
        });
        rt.frame(0.032);
        assert_eq!(rt.state.overlay, None);

        // Mod+R opens Overlay::HistorySearch
        rt.key(KeyEvent {
            key: Key::Text("r".into()),
            mods: rune::Mods::CMD,
        });
        rt.frame(0.048);
        assert_eq!(rt.state.overlay, Some(Overlay::HistorySearch));

        // Escape closes Overlay::HistorySearch, then Alt+B toggles Browser inspector
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::NONE,
        });
        rt.frame(0.064);
        rt.key(KeyEvent {
            key: Key::Text("b".into()),
            mods: rune::Mods::ALT,
        });
        rt.frame(0.080);
        assert_eq!(rt.state.app.inspector, InspectorTab::Browser);

        // Alt+A toggles PiP inspector
        rt.key(KeyEvent {
            key: Key::Text("a".into()),
            mods: rune::Mods::ALT,
        });
        rt.frame(0.096);
        assert_eq!(rt.state.app.inspector, InspectorTab::Pip);

        // Home screen `1` jumps to first recent session
        let mut home_cfg = test_cfg();
        home_cfg.demo_scene = Some("home".into());
        let mut home_rt = build_app(home_cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        home_rt.frame(0.0);
        assert!(home_rt.state.app.active_session.is_none());
        let expected_first = home_rt
            .state
            .app
            .ordered_sessions_for_shortcuts()
            .first()
            .map(|s| s.id);
        home_rt.key(KeyEvent {
            key: Key::Text("1".into()),
            mods: rune::Mods::NONE,
        });
        home_rt.frame(0.016);
        assert_eq!(home_rt.state.app.active_session, expected_first);
    }

    #[test]
    fn ctrl_k_works_even_when_composer_is_focused() {
        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // Focus the composer text area and type into it so text focus is unambiguously active.
        let placeholder = if rt.state.app.active_room().is_some_and(|r| r.is_busy()) {
            "Steer or queue a follow-up…"
        } else {
            "Ask Pi anything…"
        };
        rt.click_by_role_in("composer-card", "textbox", placeholder);
        rt.frame(0.008);
        rt.key(KeyEvent {
            key: Key::Text("hello".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.016);
        assert!(
            rt.state.composer_edit.text.contains("hello"),
            "composer textarea must be focused and receive typed input"
        );

        // Ctrl+K must still open the launcher even while the composer is focused!
        rt.key(KeyEvent {
            key: Key::Command('k'),
            mods: rune::Mods::CTRL,
        });
        rt.frame(0.024);
        assert!(
            rt.state.app.launcher_open,
            "Ctrl+K must open launcher even when composer is focused"
        );
        assert_eq!(rt.state.app.launcher_selected, 0);

        // Key::Down advances launcher selection to index 1
        rt.key(KeyEvent {
            key: Key::Down,
            mods: rune::Mods::NONE,
        });
        rt.frame(0.032);
        assert_eq!(
            rt.state.app.launcher_selected, 1,
            "Key::Down must advance launcher selection"
        );

        // Key::Escape closes launcher
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::NONE,
        });
        rt.frame(0.040);
        assert!(
            !rt.state.app.launcher_open,
            "Escape must close launcher"
        );
    }

    #[test]
    fn diff_review_keyboard_shortcuts_navigate_view_and_wrap() {
        let mut cfg = test_cfg();
        cfg.demo_scene = Some("diff".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        let cid = rt.state.app.active_session.expect("diff scene has active session");
        let files: Vec<String> = rt
            .state
            .app
            .active_room()
            .and_then(|r| r.changes.as_ref())
            .map(|c| c.files.iter().map(|f| f.path.clone()).collect())
            .expect("diff scene has changed files");
        assert!(files.len() >= 2, "diff scene must have at least 2 changed files");

        let initial_path = rt
            .state
            .app
            .active_room()
            .and_then(|r| r.selected_diff_path.clone());
        let initial_idx = initial_path
            .as_deref()
            .and_then(|p| files.iter().position(|f| f == p))
            .unwrap_or(0);

        // `j` selects next changed file
        rt.key(KeyEvent {
            key: Key::Text("j".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.016);
        let next_idx = (initial_idx + 1).min(files.len() - 1);
        assert_eq!(
            rt.state
                .app
                .active_room()
                .and_then(|r| r.selected_diff_path.as_deref()),
            Some(files[next_idx].as_str()),
            "`j` must advance selected diff file"
        );

        // `v` toggles viewed_diffs for the selected changed file
        let viewed_key = format!("{cid}:{}", files[next_idx]);
        let was_viewed = rt.state.app.viewed_diffs.contains(&viewed_key);
        rt.key(KeyEvent {
            key: Key::Text("v".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.032);
        assert_eq!(
            rt.state.app.viewed_diffs.contains(&viewed_key),
            !was_viewed,
            "`v` must toggle viewed state for selected file"
        );

        // `w` toggles diff_wrap
        let was_wrap = rt.state.diff_wrap;
        rt.key(KeyEvent {
            key: Key::Text("w".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.048);
        assert_eq!(
            rt.state.diff_wrap, !was_wrap,
            "`w` must toggle diff_wrap"
        );

        // `k` navigates back to the previous changed file
        rt.key(KeyEvent {
            key: Key::Text("k".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.064);
        assert_eq!(
            rt.state
                .app
                .active_room()
                .and_then(|r| r.selected_diff_path.as_deref()),
            Some(files[initial_idx].as_str()),
            "`k` must select previous diff file"
        );
    }

    #[test]
    fn scroll_to_entry_expands_window_and_consumes_request() {
        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        let room = rt.state.app.active_room().expect("chat scene has active room");
        let segments = build_transcript_segments(room);
        let first_entry_id = segments
            .iter()
            .find_map(|seg| match seg {
                TranscriptSegment::Entry(entry) => Some(entry.id()),
                TranscriptSegment::ActivityGroup { .. } => None,
            })
            .expect("chat scene must have at least one committed entry");
        let total_segments = segments.len();
        assert!(
            total_segments > 1,
            "chat scene must have multiple segments to test window expansion"
        );

        // Shrink transcript_limit so the earliest entry is outside the currently mounted window.
        rt.state.transcript_limit = 1;
        rt.state.scroll_to_entry_id = Some(first_entry_id);

        // Run a frame so poll() consumes scroll_to_entry_id, expands transcript_limit, and scrolls.
        rt.frame(0.016);
        assert_eq!(
            rt.state.scroll_to_entry_id, None,
            "poll() must consume scroll_to_entry_id"
        );
        assert!(
            rt.state.transcript_limit >= total_segments,
            "transcript_limit ({}) must expand to cover target entry (total segments: {total_segments})",
            rt.state.transcript_limit
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "scrolling to entry must not produce duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }

    #[test]
    fn invite_modal_renders_qr_code_and_access_mode_controls_headlessly() {
        use pp_protocol::types::{InviteGrant, InviteResponse, ServerAccessInfo, ServerEvent};

        let mut cfg = test_cfg();
        cfg.demo_scene = Some("chat".into());
        let mut rt = build_app(cfg).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // Open Invite overlay and feed a local-only invite with a real 31x31 qrcode SVG.
        rt.state.open_overlay(Overlay::Invite);
        rt.state.apply_backend_event(BackendEvent::Server(
            ServerEvent::InviteCreated(InviteResponse {
                code: "ABCD1234".into(),
                minutes: 15,
                grant: InviteGrant {
                    role: "owner".into(),
                    sessions: None,
                },
                url: "http://127.0.0.1:8787/join/ABCD1234".into(),
                svg: Some(crate::qr::tests::REAL_QRCODE_31X31_SVG.to_string()),
                alternatives: Vec::new(),
                local: true,
                access: Some(ServerAccessInfo {
                    mode: "local".into(),
                    url: None,
                }),
            }),
        ));
        rt.frame(0.016);
        assert!(
            rt.state
                .invite_qr_pixels
                .as_ref()
                .is_some_and(|(code, _)| code == "ABCD1234"),
            "InviteCreated must rasterize and cache QR pixels keyed by invite code"
        );
        assert_eq!(rt.state.effective_access_mode(), "local");
        assert!(
            rt.duplicate_keys().is_empty(),
            "invite modal (local + QR) must have no duplicate keys: {:?}",
            rt.duplicate_keys()
        );

        // Switch to Cloudflare mode and receive a remote invite with LAN alternative.
        rt.state.request_access_mode_switch("cloudflare", true);
        assert!(rt.state.access_switching);
        assert!(rt.state.regenerate_invite_on_hello);
        rt.frame(0.032);
        assert!(rt.duplicate_keys().is_empty());

        rt.state
            .apply_backend_event(BackendEvent::AccessModeSwitched {
                mode: "cloudflare".into(),
                url: Some("https://demo.trycloudflare.com".into()),
                message: "Server access switched to Cloudflare".into(),
            });
        assert!(!rt.state.access_switching);
        assert_eq!(rt.state.access_mode, "cloudflare");

        rt.state.apply_backend_event(BackendEvent::Server(
            ServerEvent::InviteCreated(InviteResponse {
                code: "WXYZ5678".into(),
                minutes: 15,
                grant: InviteGrant {
                    role: "owner".into(),
                    sessions: None,
                },
                url: "https://demo.trycloudflare.com/join/WXYZ5678".into(),
                svg: Some(crate::qr::tests::REAL_QRCODE_31X31_SVG.to_string()),
                alternatives: vec!["http://192.168.1.5:8787/join/WXYZ5678".into()],
                local: false,
                access: Some(ServerAccessInfo {
                    mode: "cloudflare".into(),
                    url: Some("https://demo.trycloudflare.com".into()),
                }),
            }),
        ));
        rt.frame(0.048);
        assert_eq!(rt.state.effective_access_mode(), "cloudflare");
        assert_eq!(
            rt.state.effective_access_url(),
            Some("https://demo.trycloudflare.com")
        );
        assert!(
            rt.state
                .invite_qr_pixels
                .as_ref()
                .is_some_and(|(code, _)| code == "WXYZ5678")
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "invite modal (cloudflare + QR + alternatives) must have no duplicate keys: {:?}",
            rt.duplicate_keys()
        );

        // Also verify Connect modal with access mode panel and external-server error banner.
        rt.state.overlay = None;
        rt.state.app.active_modal = Some(pp_state::ActiveModal::Connect);
        rt.state
            .apply_backend_event(BackendEvent::AccessModeError {
                mode: "tailscale".into(),
                message: "Server was started externally.".into(),
                external_command: Some("pi-pocket --access tailscale".into()),
            });
        rt.frame(0.064);
        assert!(
            rt.duplicate_keys().is_empty(),
            "connect modal with access mode panel must have no duplicate keys: {:?}",
            rt.duplicate_keys()
        );
    }
}
