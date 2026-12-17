//! Global keyboard handling: the capture-phase and bubble-phase key handlers.

use pp_protocol::types::ConversationId;
use pp_state::{AppAction, InspectorTab};
use rune::{Key, KeyEvent, Tx};

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
use crate::worker::BackendCommand;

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

pub(crate) fn on_key_capture(s: &mut DesktopState, ev: &KeyEvent, _tx: &mut Tx) -> bool {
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

pub(crate) fn on_key(s: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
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
