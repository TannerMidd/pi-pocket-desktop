//! Global keyboard handling: the capture-phase and bubble-phase key handlers and the shared
//! shortcut table rendered by `ui/overlays/shortcuts.rs`.

use pp_protocol::types::ConversationId;
use pp_state::{ActiveModal, AppAction, InspectorTab};
use rune::{Key, KeyEvent, KeyPlatform, Mods, PhysicalKeyCode, Tx};

use crate::app_state::{DesktopState, HoldSource, Overlay, WorkspaceBoard, assistant_enabled};
use crate::assistant_shortcut::{self, RecordKeyOutcome, ResolvedShortcut};
use crate::ui::icons;
use crate::worker::BackendCommand;

/// Logical section in the Keyboard Shortcuts sheet (matching `web/sheets/shortcuts.js`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShortcutGroup {
    Sessions,
    FolderPicker,
    Panels,
    MessageBox,
    Changes,
    Anywhere,
}

impl ShortcutGroup {
    pub(crate) const ALL: &'static [Self] = &[
        Self::Sessions,
        Self::FolderPicker,
        Self::Panels,
        Self::MessageBox,
        Self::Changes,
        Self::Anywhere,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Sessions => "Sessions",
            Self::FolderPicker => "Folder picker",
            Self::Panels => "Panels",
            Self::MessageBox => "Message box",
            Self::Changes => "Changes",
            Self::Anywhere => "Anywhere",
        }
    }
}

/// Which global dispatch phase (if any) executes a [`ShortcutEntry`] in `keys.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShortcutPhase {
    Capture,
    Bubble,
    CaptureAndBubble,
    Contextual,
}

/// Unique identifier for every entry in [`SHORTCUT_TABLE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShortcutId {
    Launcher,
    AltDigits,
    HomeDigits,
    AltArrows,
    NewSession,
    NewSessionFavorite,
    HoldAlt,
    ToggleSidebar,
    SessionMenu,
    SidebarModClick,
    SidebarShiftClick,
    FolderModL,
    FolderSlashOrTilde,
    FolderBackspace,
    FolderModEnter,
    AltBrowser,
    AltFilesChanges,
    AltWidget,
    AltPip,
    AltPeeks,
    AltThinking,
    ModelPicker,
    FindInSession,
    CyclePanes,
    ComposerSlash,
    ComposerAt,
    ComposerBang,
    ComposerHistoryUp,
    ComposerModEnter,
    HistorySearch,
    AltDictate,
    AbortRun,
    ChangesNextPrevFile,
    ChangesNextPrevChange,
    ChangesViewed,
    ChangesLayout,
    ChangesWrap,
    ShortcutsSheet,
    CloseOpen,
    RevealFileModClick,
}

/// One row of the single shared shortcut table used by both `keys.rs` and `ui/overlays/shortcuts.rs`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShortcutEntry {
    pub(crate) id: ShortcutId,
    pub(crate) key_id: &'static str,
    pub(crate) group: ShortcutGroup,
    pub(crate) keys: &'static str,
    pub(crate) description: &'static str,
    pub(crate) phase: ShortcutPhase,
}

/// The letters with Command that the app uses while a widget's page has the keyboard. A test holds them to the table.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const APP_COMMANDS: [char; 7] = ['k', 'n', 'b', 'm', 'f', 'r', '/'];

/// Single source of truth for global keyboard shortcuts and the Keyboard Shortcuts sheet (P-037).
pub(crate) const SHORTCUT_TABLE: &[ShortcutEntry] = &[
    // Sessions
    ShortcutEntry {
        id: ShortcutId::Launcher,
        key_id: "launcher",
        group: ShortcutGroup::Sessions,
        keys: "Mod K",
        description: "Launcher: sessions, actions, themes",
        phase: ShortcutPhase::Capture,
    },
    ShortcutEntry {
        id: ShortcutId::AltDigits,
        key_id: "alt-digits",
        group: ShortcutGroup::Sessions,
        keys: "Alt 1 … Alt 9",
        description: "Jump to a session (pinned & recent order)",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::HomeDigits,
        key_id: "home-digits",
        group: ShortcutGroup::Sessions,
        keys: "1 … 5",
        description: "On the home screen: jump to a recent session",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::AltArrows,
        key_id: "alt-arrows",
        group: ShortcutGroup::Sessions,
        keys: "Alt ↑ or Alt ↓",
        description: "Previous or next session",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::NewSession,
        key_id: "new-session",
        group: ShortcutGroup::Sessions,
        keys: "Alt N or Mod N",
        description: "New session",
        phase: ShortcutPhase::CaptureAndBubble,
    },
    ShortcutEntry {
        id: ShortcutId::NewSessionFavorite,
        key_id: "new-session-fav",
        group: ShortcutGroup::Sessions,
        keys: "Mod 1 … Mod 9",
        description: "In New session: start in a favorite folder",
        phase: ShortcutPhase::Capture,
    },
    ShortcutEntry {
        id: ShortcutId::HoldAlt,
        key_id: "hold-alt",
        group: ShortcutGroup::Sessions,
        keys: "Alt",
        description: "Hold to see session numbers",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::ToggleSidebar,
        key_id: "toggle-sidebar",
        group: ShortcutGroup::Sessions,
        keys: "Mod B",
        description: "Fold or unfold the sidebar",
        phase: ShortcutPhase::Capture,
    },
    ShortcutEntry {
        id: ShortcutId::SessionMenu,
        key_id: "session-menu",
        group: ShortcutGroup::Sessions,
        keys: "Shift F10 or Menu",
        description: "On a focused session: open session actions",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::SidebarModClick,
        key_id: "sidebar-mod-click",
        group: ShortcutGroup::Sessions,
        keys: "Mod Click",
        description: "In the sidebar: select or unselect a session",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::SidebarShiftClick,
        key_id: "sidebar-shift-click",
        group: ShortcutGroup::Sessions,
        keys: "Shift Click",
        description: "In the sidebar: select a run of sessions, or open Family Board on a linked pill",
        phase: ShortcutPhase::Contextual,
    },
    // Folder picker
    ShortcutEntry {
        id: ShortcutId::FolderModL,
        key_id: "folder-mod-l",
        group: ShortcutGroup::FolderPicker,
        keys: "Mod L",
        description: "Type a folder path",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::FolderSlashOrTilde,
        key_id: "folder-slash-tilde",
        group: ShortcutGroup::FolderPicker,
        keys: "/ or ~",
        description: "Start typing a path from root or home",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::FolderBackspace,
        key_id: "folder-backspace",
        group: ShortcutGroup::FolderPicker,
        keys: "Backspace",
        description: "Up one folder",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::FolderModEnter,
        key_id: "folder-mod-enter",
        group: ShortcutGroup::FolderPicker,
        keys: "Mod Enter",
        description: "Confirm the selected or current folder",
        phase: ShortcutPhase::Contextual,
    },
    // Panels
    ShortcutEntry {
        id: ShortcutId::AltBrowser,
        key_id: "alt-browser",
        group: ShortcutGroup::Panels,
        keys: "Alt B",
        description: "Open or close the browser",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::AltFilesChanges,
        key_id: "alt-files-changes",
        group: ShortcutGroup::Panels,
        keys: "Alt E",
        description: "Toggle Files & Changes panel",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::AltWidget,
        key_id: "alt-widget",
        group: ShortcutGroup::Panels,
        keys: "Alt W",
        description: "Go to the next widget",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::AltPip,
        key_id: "alt-pip",
        group: ShortcutGroup::Panels,
        keys: "Alt A",
        description: "Toggle PiP",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::AltPeeks,
        key_id: "alt-peeks",
        group: ShortcutGroup::Panels,
        keys: "Alt P",
        description: "Show or hide peek tiles",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::AltThinking,
        key_id: "alt-thinking",
        group: ShortcutGroup::Panels,
        keys: "Alt T",
        description: "Show thinking folded or open, or turn it off",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::ModelPicker,
        key_id: "model-picker",
        group: ShortcutGroup::Panels,
        keys: "Mod M",
        description: "Switch model & reasoning",
        phase: ShortcutPhase::Capture,
    },
    ShortcutEntry {
        id: ShortcutId::FindInSession,
        key_id: "find-in-session",
        group: ShortcutGroup::Panels,
        keys: "Mod F",
        description: "Find in this session",
        phase: ShortcutPhase::Capture,
    },
    ShortcutEntry {
        id: ShortcutId::CyclePanes,
        key_id: "cycle-panes",
        group: ShortcutGroup::Panels,
        keys: "F6 or Shift F6",
        description: "Next or previous pane",
        phase: ShortcutPhase::Capture,
    },
    // Message box
    ShortcutEntry {
        id: ShortcutId::ComposerSlash,
        key_id: "composer-slash",
        group: ShortcutGroup::MessageBox,
        keys: "/",
        description: "Commands",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::ComposerAt,
        key_id: "composer-at",
        group: ShortcutGroup::MessageBox,
        keys: "@",
        description: "Mention a file or folder",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::ComposerBang,
        key_id: "composer-bang",
        group: ShortcutGroup::MessageBox,
        keys: "!",
        description: "Run a command (!! keeps it from Pi)",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::ComposerHistoryUp,
        key_id: "composer-history-up",
        group: ShortcutGroup::MessageBox,
        keys: "↑",
        description: "In an empty box: what you sent before",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::ComposerModEnter,
        key_id: "composer-mod-enter",
        group: ShortcutGroup::MessageBox,
        keys: "Mod Enter",
        description: "Send with the other mode (Steer / Queue)",
        phase: ShortcutPhase::Contextual,
    },
    ShortcutEntry {
        id: ShortcutId::HistorySearch,
        key_id: "history-search",
        group: ShortcutGroup::MessageBox,
        keys: "Mod R",
        description: "Search what you sent before",
        phase: ShortcutPhase::Capture,
    },
    ShortcutEntry {
        id: ShortcutId::AltDictate,
        key_id: "alt-dictate",
        group: ShortcutGroup::MessageBox,
        keys: "Alt V",
        description: "Start or stop dictation",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::AbortRun,
        key_id: "abort-run",
        group: ShortcutGroup::MessageBox,
        keys: "Esc Esc",
        description: "Stop Pi while it works",
        phase: ShortcutPhase::Bubble,
    },
    // Changes
    ShortcutEntry {
        id: ShortcutId::ChangesNextPrevFile,
        key_id: "changes-files",
        group: ShortcutGroup::Changes,
        keys: "j or k",
        description: "The next or previous file",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::ChangesNextPrevChange,
        key_id: "changes-hunks",
        group: ShortcutGroup::Changes,
        keys: "n or p",
        description: "The next or previous change",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::ChangesViewed,
        key_id: "changes-viewed",
        group: ShortcutGroup::Changes,
        keys: "v",
        description: "Mark the file viewed, or not",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::ChangesLayout,
        key_id: "changes-layout",
        group: ShortcutGroup::Changes,
        keys: "s",
        description: "The layout: auto, split, or unified",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::ChangesWrap,
        key_id: "changes-wrap",
        group: ShortcutGroup::Changes,
        keys: "w",
        description: "Wrap long lines, or not",
        phase: ShortcutPhase::Bubble,
    },
    // Anywhere
    ShortcutEntry {
        id: ShortcutId::ShortcutsSheet,
        key_id: "shortcuts-sheet",
        group: ShortcutGroup::Anywhere,
        keys: "? or Mod /",
        description: "This list, outside a text field",
        phase: ShortcutPhase::CaptureAndBubble,
    },
    ShortcutEntry {
        id: ShortcutId::CloseOpen,
        key_id: "close-open",
        group: ShortcutGroup::Anywhere,
        keys: "Esc",
        description: "Close what is open",
        phase: ShortcutPhase::Bubble,
    },
    ShortcutEntry {
        id: ShortcutId::RevealFileModClick,
        key_id: "reveal-file-mod-click",
        group: ShortcutGroup::Anywhere,
        keys: "Mod Click",
        description: "Reveal file path in server file manager (owner)",
        phase: ShortcutPhase::Contextual,
    },
];

/// Formats a shortcut chord string with the platform primary modifier (`Ctrl ` or `⌘`).
pub(crate) fn format_shortcut_keys(spec: &str) -> String {
    spec.replace("Mod ", icons::MOD_KEY)
}

/// Whether the app's Mod key is held: ⌘ on macOS, Ctrl elsewhere (web `app.js`: `metaKey` on
/// Apple, `ctrlKey` elsewhere). On macOS, Control+letter stays a text binding of the field
/// (Control+K deletes to the line end) and is no app shortcut (CIFIX-1).
pub(crate) fn mod_held(mods: Mods, platform: KeyPlatform) -> bool {
    mods.primary() || (platform != KeyPlatform::Mac && mods.ctrl)
}

/// The lowercase letter or digit of an Alt chord. Option on macOS types another character
/// (Option+B types "∫"), so past a typed letter or digit this is the key's own: its character
/// with no modifier (`Tx::key_base`), else where it sits on the keyboard (`Tx::physical_key`),
/// as the web matches `event.code` (CIFIX-1).
fn alt_chord_char(ev: &KeyEvent, tx: &Tx) -> Option<char> {
    let alnum = |c: char| c.is_ascii_alphanumeric().then(|| c.to_ascii_lowercase());
    if let Key::Text(t) = &ev.key {
        let mut chars = t.chars();
        if let (Some(c), None) = (chars.next(), chars.next())
            && let Some(c) = alnum(c)
        {
            return Some(c);
        }
    }
    tx.key_base()
        .and_then(alnum)
        .or_else(|| tx.physical_key().and_then(physical_alnum))
}

/// The letter or digit printed on a key of a US keyboard.
fn physical_alnum(code: PhysicalKeyCode) -> Option<char> {
    use PhysicalKeyCode as P;

    const KEYS: [(PhysicalKeyCode, char); 36] = [
        (P::KeyA, 'a'),
        (P::KeyB, 'b'),
        (P::KeyC, 'c'),
        (P::KeyD, 'd'),
        (P::KeyE, 'e'),
        (P::KeyF, 'f'),
        (P::KeyG, 'g'),
        (P::KeyH, 'h'),
        (P::KeyI, 'i'),
        (P::KeyJ, 'j'),
        (P::KeyK, 'k'),
        (P::KeyL, 'l'),
        (P::KeyM, 'm'),
        (P::KeyN, 'n'),
        (P::KeyO, 'o'),
        (P::KeyP, 'p'),
        (P::KeyQ, 'q'),
        (P::KeyR, 'r'),
        (P::KeyS, 's'),
        (P::KeyT, 't'),
        (P::KeyU, 'u'),
        (P::KeyV, 'v'),
        (P::KeyW, 'w'),
        (P::KeyX, 'x'),
        (P::KeyY, 'y'),
        (P::KeyZ, 'z'),
        (P::Digit0, '0'),
        (P::Digit1, '1'),
        (P::Digit2, '2'),
        (P::Digit3, '3'),
        (P::Digit4, '4'),
        (P::Digit5, '5'),
        (P::Digit6, '6'),
        (P::Digit7, '7'),
        (P::Digit8, '8'),
        (P::Digit9, '9'),
    ];
    KEYS.iter().find(|(k, _)| *k == code).map(|&(_, c)| c)
}

fn is_cmd(ev: &KeyEvent, ch: char, platform: KeyPlatform) -> bool {
    if ev.is_command(ch) {
        return true;
    }
    if !mod_held(ev.mods, platform) {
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

/// Extracts `1..=9` from a `Mod+1…9` chord (with neither Alt nor Shift held).
fn mod_digit(ev: &KeyEvent, platform: KeyPlatform) -> Option<usize> {
    if ev.mods.alt || ev.mods.shift {
        return None;
    }
    match &ev.key {
        Key::Command(c) if ('1'..='9').contains(c) => Some((*c as u8 - b'0') as usize),
        Key::Text(t)
            if mod_held(ev.mods, platform)
                && t.len() == 1
                && (b'1'..=b'9').contains(&t.as_bytes()[0]) =>
        {
            Some((t.as_bytes()[0] - b'0') as usize)
        }
        _ => None,
    }
}

/// Handles `Mod+1…9` inside the New Session modal (`P-023`, matching `web/sheets/folder.js:344-378`).
fn try_new_session_favorite_digit(s: &mut DesktopState, ev: &KeyEvent, tx: &Tx) -> bool {
    if s.app.active_modal != Some(ActiveModal::NewSession)
        || s.app.launcher_open
        || s.overlay.is_some()
    {
        return false;
    }
    let Some(digit) = mod_digit(ev, tx.key_platform()) else {
        return false;
    };
    let Some(favorite) = s.app.folder_favorites.get(digit - 1).cloned() else {
        return false;
    };

    if s.app.new_session_worktree {
        let edited = s.new_session_cwd_edit.text.trim();
        let current_cwd = if !edited.is_empty() {
            edited
        } else {
            s.app.new_session_cwd.trim()
        };
        if favorite != current_cwd {
            s.app.new_session_cwd = favorite.clone();
            s.new_session_cwd_edit.replace_text(&favorite);
            s.dispatch(AppAction::BrowseFs {
                path: Some(favorite.clone()),
                hidden: false,
            });
            s.send_command(BackendCommand::LoadWorktreePreview {
                conv_id: None,
                cwd: Some(favorite),
            });
            return true;
        }
        let ready = s
            .app
            .worktree_previews
            .get(favorite.as_str())
            .is_some_and(|p| p.ok && p.status == "ready");
        if !ready {
            return true;
        }
        let raw_title = s.new_session_title_edit.text.trim().to_string();
        let title = (!raw_title.is_empty()).then_some(raw_title);
        s.dispatch(AppAction::CreateSession {
            cwd: favorite,
            title,
            worktree: true,
        });
        s.app.active_modal = None;
        s.surface_text_edits.remove("new_folder");
        return true;
    }

    let raw_title = s.new_session_title_edit.text.trim().to_string();
    let title = (!raw_title.is_empty()).then_some(raw_title);
    s.dispatch(AppAction::CreateSession {
        cwd: favorite,
        title,
        worktree: false,
    });
    s.app.active_modal = None;
    s.surface_text_edits.remove("new_folder");
    true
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
    let patch = s
        .app
        .rooms
        .get(&cid)
        .filter(|r| r.selected_diff_path.as_deref() == Some(path.as_str()))
        .and_then(|r| r.selected_diff_patch.clone());
    s.app.toggle_diff_viewed(cid, &path, patch.as_deref());
    s.bump_changes_ui();
    s.save_prefs();
    true
}

fn changes_shortcut_ready(s: &DesktopState, ev: &KeyEvent, tx: &Tx, mod_key: bool) -> bool {
    s.app.inspector == InspectorTab::Changes
        && !tx.text_focused()
        && !mod_key
        && !ev.mods.alt
        && !ev.mods.ctrl
        && s.overlay.is_none()
        && s.app.active_modal.is_none()
        && !s.app.launcher_open
        && !s.assistant.is_open()
        && s.workspace_board.is_none()
}

fn has_escape_layer(s: &DesktopState) -> bool {
    s.assistant.is_open()
        || s.app.launcher_open
        || s.overlay.is_some()
        || s.app.active_modal.is_some()
        || s.pip_float.open
        || s.workspace_board.is_some()
        || !s.app.multi_selected.is_empty()
}

fn dispatch_capture_entry(
    id: ShortcutId,
    s: &mut DesktopState,
    ev: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    let platform = tx.key_platform();
    match id {
        ShortcutId::CyclePanes => crate::ui::pane_focus::handle_pane_cycle_key(s, ev, tx),
        ShortcutId::Launcher if is_cmd(ev, 'k', platform) => {
            if s.app.launcher_open {
                s.close_launcher(false);
            } else {
                s.open_launcher("");
            }
            true
        }
        ShortcutId::ToggleSidebar if is_cmd(ev, 'b', platform) => {
            s.run_named_action("toggle-sidebar");
            true
        }
        ShortcutId::FindInSession
            if is_cmd(ev, 'f', platform) && s.app.active_session.is_some() =>
        {
            s.open_find("");
            true
        }
        ShortcutId::ModelPicker if is_cmd(ev, 'm', platform) => {
            s.open_overlay(Overlay::ModelPicker);
            true
        }
        ShortcutId::ShortcutsSheet if is_cmd(ev, '/', platform) => {
            s.open_overlay(Overlay::Shortcuts);
            true
        }
        ShortcutId::HistorySearch
            if is_cmd(ev, 'r', platform) && s.app.active_session.is_some() =>
        {
            s.open_overlay(Overlay::HistorySearch);
            true
        }
        ShortcutId::NewSession
            if is_cmd(ev, 'n', platform)
                && !s.app.launcher_open
                && s.app.active_modal != Some(ActiveModal::ModelPicker)
                && s.overlay != Some(Overlay::ModelPicker) =>
        {
            s.run_named_action("new-session");
            true
        }
        ShortcutId::NewSessionFavorite => try_new_session_favorite_digit(s, ev, tx),
        _ => false,
    }
}

fn dispatch_bubble_entry(
    id: ShortcutId,
    s: &mut DesktopState,
    ev: &KeyEvent,
    tx: &mut Tx,
    mod_key: bool,
) -> bool {
    let alt_only = ev.mods.alt && !mod_key;
    let alt_key = alt_only.then(|| alt_chord_char(ev, tx)).flatten();
    match id {
        ShortcutId::AltDigits if alt_only => {
            if let Some(c) = alt_key
                && c.is_ascii_digit()
            {
                let d = (c as u8 - b'0') as usize;
                if (1..=9).contains(&d) {
                    let ordered = s.app.ordered_sessions_for_shortcuts();
                    if let Some(sess) = ordered.get(d - 1) {
                        let id = sess.id;
                        s.select_session(id);
                        return true;
                    }
                }
            }
            false
        }
        ShortcutId::NewSession if alt_only => {
            if alt_key == Some('n') {
                s.run_named_action("new-session");
                return true;
            }
            false
        }
        ShortcutId::AltWidget if alt_only => alt_key == Some('w') && s.next_pane(tx),
        ShortcutId::AltFilesChanges if alt_only => {
            if alt_key == Some('e') {
                s.open_inspector(InspectorTab::Changes);
                return true;
            }
            false
        }
        ShortcutId::AltPeeks if alt_only => {
            if alt_key == Some('p') {
                s.toggle_peeks();
                return true;
            }
            false
        }
        ShortcutId::AltBrowser if alt_only => {
            if alt_key == Some('b') && s.app.action_available("toggle-browser") {
                s.open_inspector(InspectorTab::Browser);
                return true;
            }
            false
        }
        ShortcutId::AltPip if alt_only => {
            if alt_key == Some('a') {
                s.toggle_pip();
                return true;
            }
            false
        }
        ShortcutId::AltThinking if alt_only => {
            if alt_key == Some('t') {
                s.run_named_action("toggle-thinking");
                return true;
            }
            false
        }
        ShortcutId::AltDictate if alt_only => {
            alt_key == Some('v') && s.toggle_dictation_newest_box()
        }
        ShortcutId::AltArrows if alt_only => match &ev.key {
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
                false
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
                false
            }
            _ => false,
        },
        ShortcutId::AbortRun if matches!(ev.key, Key::Escape) && !has_escape_layer(s) => {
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
            false
        }
        ShortcutId::CloseOpen if matches!(ev.key, Key::Escape) => {
            if s.assistant.is_open() {
                s.close_assistant();
                return true;
            }
            if s.app.launcher_open {
                s.close_launcher(false);
                return true;
            }
            let picker_on_top = match s.overlay {
                Some(Overlay::ModelPicker) => true,
                None => s.app.active_modal == Some(ActiveModal::ModelPicker),
                _ => false,
            };
            if picker_on_top {
                if crate::ui::overlays::handle_model_picker_escape(s, tx) {
                    return true;
                }
                crate::ui::overlays::clear_model_picker_state(s);
                s.app.active_modal = None;
                s.overlay = None;
                return true;
            }
            if let Some(ov) = s.overlay.take() {
                if matches!(ov, Overlay::AgyRunView) {
                    s.agy_stop_armed = false;
                    s.send_command(BackendCommand::StopAgyPolling);
                }
                return true;
            }
            if let Some(modal) = s.app.active_modal {
                if crate::app_state::is_workspace_modal(modal) {
                    if crate::ui::sheets_settings::handle_settings_workspace_escape(s, tx) {
                        return true;
                    }
                    crate::ui::sheets_settings::reset_settings_workspace_state(s);
                }
                s.app.active_modal = None;
                s.app.preview_palette_id = None;
                return true;
            }
            if s.pip_float.open {
                s.close_pip();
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
            if s.app.inspector.is_open() {
                let cur = s.app.inspector;
                s.open_inspector(cur);
                return true;
            }
            false
        }
        ShortcutId::ChangesNextPrevFile if changes_shortcut_ready(s, ev, tx, mod_key) => {
            match &ev.key {
                Key::Text(c) if c == "j" => step_diff_selection(s, 1),
                Key::Text(c) if c == "k" => step_diff_selection(s, -1),
                _ => false,
            }
        }
        ShortcutId::ChangesNextPrevChange if changes_shortcut_ready(s, ev, tx, mod_key) => {
            match &ev.key {
                Key::Text(c) if c == "n" => s.step_diff_change(true, tx),
                Key::Text(c) if c == "p" => s.step_diff_change(false, tx),
                _ => false,
            }
        }
        ShortcutId::ChangesViewed if changes_shortcut_ready(s, ev, tx, mod_key) => {
            matches!(&ev.key, Key::Text(c) if c == "v") && toggle_selected_diff_viewed(s)
        }
        ShortcutId::ChangesLayout if changes_shortcut_ready(s, ev, tx, mod_key) => {
            if matches!(&ev.key, Key::Text(c) if c == "s") {
                s.cycle_diff_layout();
                true
            } else {
                false
            }
        }
        ShortcutId::ChangesWrap if changes_shortcut_ready(s, ev, tx, mod_key) => {
            if matches!(&ev.key, Key::Text(c) if c == "w") {
                s.diff_wrap = !s.diff_wrap;
                s.diff_state.set_wrap(s.diff_wrap);
                true
            } else {
                false
            }
        }
        ShortcutId::HomeDigits
            if !mod_key
                && !ev.mods.alt
                && !ev.mods.ctrl
                && !tx.text_focused()
                && s.app.active_session.is_none()
                && s.overlay.is_none()
                && s.app.active_modal.is_none()
                && !s.app.launcher_open
                && !s.assistant.is_open()
                && s.workspace_board.is_none() =>
        {
            if let Key::Text(c) = &ev.key
                && c.len() == 1
                && (b'1'..=b'5').contains(&c.as_bytes()[0])
            {
                let idx = (c.as_bytes()[0] - b'1') as usize;
                let ordered = s.app.ordered_sessions_for_shortcuts();
                if let Some(sess) = ordered.get(idx) {
                    let id = sess.id;
                    s.select_session(id);
                    return true;
                }
            }
            false
        }
        ShortcutId::ShortcutsSheet
            if !mod_key
                && !ev.mods.alt
                && !tx.text_focused()
                && matches!(&ev.key, Key::Text(c) if c == "?")
                && !s.app.launcher_open
                && !s.assistant.is_open()
                && s.overlay.is_none()
                && s.app.active_modal.is_none() =>
        {
            s.open_overlay(Overlay::Shortcuts);
            true
        }
        _ => false,
    }
}

fn handle_assistant_shortcut_recording(
    s: &mut DesktopState,
    ev: &KeyEvent,
    tx: &mut Tx,
) -> Option<bool> {
    if !s.settings_ws.recording_assistant_shortcut {
        return None;
    }
    let workspace_on_top = s
        .app
        .active_modal
        .is_some_and(crate::app_state::is_workspace_modal)
        && !s.app.launcher_open
        && s.overlay.is_none()
        && !s.assistant.is_open();
    if !workspace_on_top {
        s.settings_ws.recording_assistant_shortcut = false;
        return None;
    }
    if ev.key == Key::Tab && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.cmd {
        s.settings_ws.recording_assistant_shortcut = false;
        return Some(false);
    }
    let platform = tx.key_platform();
    match assistant_shortcut::record_key(ev, tx, platform) {
        RecordKeyOutcome::Pending => Some(true),
        RecordKeyOutcome::Cancel => {
            s.settings_ws.recording_assistant_shortcut = false;
            s.settings_ws.shortcut_status = None;
            Some(true)
        }
        RecordKeyOutcome::Refused(reason) => {
            s.settings_ws.shortcut_status = Some((reason, true));
            Some(true)
        }
        RecordKeyOutcome::Accepted(shortcut) => {
            s.settings_ws.recording_assistant_shortcut = false;
            let resolved = ResolvedShortcut::from_custom(&shortcut);
            let label = assistant_shortcut::shortcut_text(&resolved, platform);
            s.app.assistant_shortcut = Some(shortcut);
            s.settings_ws.shortcut_status = Some((format!("Saved: {label}"), false));
            s.save_prefs();
            Some(true)
        }
    }
}

fn handle_assistant_key_down(s: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let platform = tx.key_platform();
    let sc = s.resolved_assistant_shortcut(platform);
    let alt_graph = tx.key_modifier_state().alt_graph();
    if s.assistant.hold_source == Some(HoldSource::Key)
        && !assistant_shortcut::modifiers_held(ev.mods, alt_graph, &sc, platform)
    {
        s.release_assistant_hold(Some(HoldSource::Key));
    }
    if let Some(code) = assistant_shortcut::event_code(ev, tx)
        && s.assistant.pressed_code.as_deref() == Some(code.as_str())
        && tx.key_repeat()
    {
        return true;
    }
    if assistant_shortcut::matches_shortcut(ev, tx, &sc, platform) && assistant_enabled(s) {
        if !tx.key_repeat() {
            s.assistant.pressed_code = assistant_shortcut::event_code(ev, tx);
            s.start_assistant_hold(HoldSource::Key);
        }
        return true;
    }
    if s.assistant.is_open() && matches!(ev.key, Key::Escape) && ev.mods == Mods::NONE {
        s.close_assistant();
        return true;
    }
    false
}

pub(crate) fn on_key_up_capture(s: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let platform = tx.key_platform();
    let sc = s.resolved_assistant_shortcut(platform);
    let mut handled = false;
    if s.assistant.hold_source == Some(HoldSource::Key)
        && assistant_shortcut::releases_shortcut(ev, tx, &sc, platform)
    {
        s.release_assistant_hold(Some(HoldSource::Key));
        handled = true;
    }
    if let Some(code) = assistant_shortcut::event_code(ev, tx)
        && s.assistant.pressed_code.as_deref() == Some(code.as_str())
    {
        s.assistant.pressed_code = None;
        handled = true;
    }
    handled
}

pub(crate) fn on_key_capture(s: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.setup_shown() {
        return false;
    }
    if let Some(handled) = handle_assistant_shortcut_recording(s, ev, tx) {
        return handled;
    }
    if handle_assistant_key_down(s, ev, tx) {
        return true;
    }
    for entry in SHORTCUT_TABLE {
        if matches!(
            entry.phase,
            ShortcutPhase::Capture | ShortcutPhase::CaptureAndBubble
        ) && dispatch_capture_entry(entry.id, s, ev, tx)
        {
            return true;
        }
    }
    false
}

pub(crate) fn on_key(s: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.setup_shown() {
        let closes = ev.key == Key::Escape && s.setup_reopened() && s.app.active_modal.is_none();
        if closes {
            s.end_setup();
        }
        return closes;
    }
    let mod_key = mod_held(ev.mods, tx.key_platform()) || matches!(ev.key, Key::Command(_));

    if on_key_capture(s, ev, tx) {
        return true;
    }

    if crate::ui::sheets_settings::handle_settings_workspace_key(s, ev, tx) {
        return true;
    }

    // Launcher navigation fallback (when search input isn't focused, X-17). It runs before
    // bubble shortcuts so Esc keeps launcher semantics (Branches -> Main, scoped -> All, close).
    if s.app.launcher_open && crate::ui::overlays::handle_launcher_key(s, ev, tx) {
        return true;
    }

    // Dispatch table-driven bubble shortcuts (Alt chords, Escape / Esc Esc, Changes keys, Home 1..5, `?`).
    for entry in SHORTCUT_TABLE {
        if matches!(
            entry.phase,
            ShortcutPhase::Bubble | ShortcutPhase::CaptureAndBubble
        ) && dispatch_bubble_entry(entry.id, s, ev, tx, mod_key)
        {
            return true;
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
        && !s.assistant.is_open()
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

    false
}

#[cfg(test)]
mod b225c_tests {
    use super::{SHORTCUT_TABLE, ShortcutGroup, format_shortcut_keys};
    use pp_protocol::types::{
        ChangedFile, ChangesResponse, RepoMeta, ServerEvent, WorktreePreview,
    };
    use pp_state::{ActiveModal, AppAction, DiffLayout, InspectorTab, SidebarTab, apply_server_event};
    use rune::{Env, Key, KeyEvent, Mods, PhysicalInput, Runtime};
    use rune_kit::diff::DiffMode;
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::{DesktopState, Overlay};
    use crate::build_app;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::{BackendCommand, BackendEvent, LaunchConfig};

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

    fn has_live_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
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

    #[inline(never)]
    fn p023_direct_start_scenario() {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut rt = build_app(demo_cfg("chat")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.cmd_tx = Some(tx);
            s.app.demo_mode = false;
            s.app.active_modal = Some(ActiveModal::NewSession);
            s.app.new_session_worktree = false;
            s.app.folder_favorites = vec![
                "/home/dev/shop-web".into(),
                "/home/dev/rune-canvas".into(),
            ];
            s.new_session_title_edit.replace_text("Quick fav");
        });
        step_frames(&mut rt, &mut clock, 4);

        // Mod+2 while New Session modal is open (even with title input focused) starts in favorite #2.
        rt.key(KeyEvent {
            key: Key::Command('2'),
            mods: Mods::CMD,
        });
        step_frames(&mut rt, &mut clock, 4);

        assert_eq!(
            rt.state.app.active_modal, None,
            "P-023: Mod+2 in New Session must close the modal after starting"
        );
        let mut created = None;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::App(AppAction::CreateSession {
                cwd,
                title,
                worktree,
            }) = cmd
            {
                created = Some((cwd, title, worktree));
            }
        }
        assert_eq!(
            created,
            Some((
                "/home/dev/rune-canvas".to_string(),
                Some("Quick fav".to_string()),
                false
            )),
            "P-023: Mod+2 must dispatch CreateSession for favorite #2"
        );
    }

    #[inline(never)]
    fn p023_worktree_two_step_scenario() {
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut rt = build_app(demo_cfg("chat")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.cmd_tx = Some(tx);
            s.app.demo_mode = false;
            s.app.active_modal = Some(ActiveModal::NewSession);
            s.app.new_session_worktree = true;
            s.app.new_session_cwd = "/home/dev/other".into();
            s.new_session_cwd_edit.replace_text("/home/dev/other");
            s.app.folder_favorites = vec!["/home/dev/shop-web".into()];
        });
        step_frames(&mut rt, &mut clock, 4);

        // With worktree enabled and favorite != current cwd, Mod+1 selects the favorite and requests preview.
        rt.key(KeyEvent {
            key: Key::Text("1".into()),
            mods: Mods::CMD,
        });
        step_frames(&mut rt, &mut clock, 4);

        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::NewSession),
            "P-023: with worktree on, first Mod+1 on a different folder must keep modal open"
        );
        assert_eq!(
            rt.state.app.new_session_cwd, "/home/dev/shop-web",
            "P-023: first Mod+1 must select favorite #1"
        );

        // Once worktree preview is ready for that favorite, pressing Mod+1 again creates the session.
        while rx.try_recv().is_ok() {}
        rt.update(|s, _| {
            apply_server_event(
                &mut s.app,
                ServerEvent::WorktreePreviewLoaded {
                    conversation_id: None,
                    cwd: None,
                    preview: WorktreePreview {
                        ok: true,
                        status: "ready".into(),
                        path: Some("/home/dev/shop-web".into()),
                        ..Default::default()
                    },
                },
            );
        });
        step_frames(&mut rt, &mut clock, 2);

        rt.key(KeyEvent {
            key: Key::Command('1'),
            mods: Mods::CMD,
        });
        step_frames(&mut rt, &mut clock, 4);

        assert_eq!(
            rt.state.app.active_modal, None,
            "P-023: second Mod+1 with ready worktree preview must close modal"
        );
        let mut created = None;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::App(AppAction::CreateSession { cwd, worktree, .. }) = cmd {
                created = Some((cwd, worktree));
            }
        }
        assert_eq!(
            created,
            Some(("/home/dev/shop-web".to_string(), true)),
            "P-023: second Mod+1 must dispatch worktree CreateSession for favorite #1"
        );
    }

    #[test]
    fn a_page_gives_the_app_each_command_letter_of_the_table() {
        let mut table: Vec<char> = SHORTCUT_TABLE
            .iter()
            .filter(|e| matches!(e.phase, super::ShortcutPhase::Capture | super::ShortcutPhase::CaptureAndBubble))
            .flat_map(|e| e.keys.split(" or "))
            .filter_map(|keys| keys.strip_prefix("Mod "))
            .filter(|key| key.chars().count() == 1)
            .filter_map(|key| key.to_ascii_lowercase().chars().next())
            .collect();
        let mut app = super::APP_COMMANDS.to_vec();
        table.sort_unstable();
        app.sort_unstable();
        assert_eq!(app, table);
    }

    #[test]
    fn b225c_p023_mod_digit_starts_in_favorite() {
        p023_direct_start_scenario();
        p023_worktree_two_step_scenario();
    }

    #[inline(never)]
    fn p034_alt_badges_scenario() {
        let mut rt = build_app(demo_cfg("chat")).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.sidebar_folded = false;
            s.app.sidebar_tab = SidebarTab::Recent;
            s.app.show_session_tabs = true;
            s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
        });
        step_frames(&mut rt, &mut clock, 4);

        let ordered_ids: Vec<u64> = rt
            .state
            .app
            .ordered_sessions_for_shortcuts()
            .into_iter()
            .take(9)
            .map(|s| s.id)
            .collect();
        assert!(ordered_ids.len() >= 2, "demo chat scene needs at least 2 sessions");

        // Before holding Alt: no Alt number badges appear on sidebar rows or top-bar tabs.
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("sess-alt-num-"))),
            "P-034: sidebar Alt number badges must not show before Alt is held"
        );
        assert!(
            !rt.elements().iter().any(|e| !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("session-tab-alt-num-"))),
            "P-034: top-bar Alt badges must not show before Alt is held"
        );

        // Hold Alt via physical modifier observation.
        rt.physical_observation(PhysicalInput::Modifiers(Mods::ALT));
        step_frames(&mut rt, &mut clock, 4);

        assert!(rt.duplicate_keys().is_empty(), "P-034: no duplicate keys while Alt held");
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "p034-alt-held-sidebar");

        let first_id = ordered_ids[0];
        let second_id = ordered_ids[1];
        let alt_keys: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key)
            .filter(|k| k.starts_with("sess-alt-num-"))
            .collect();
        let first_key = alt_keys
            .iter()
            .find(|k| k.ends_with(&format!("-{first_id}")))
            .unwrap_or_else(|| {
                panic!("P-034: expected sidebar Alt badge for first session {first_id}; got {alt_keys:?}")
            });
        assert_eq!(
            text_inside_key(&rt, first_key),
            "1",
            "P-034: first shortcut session must show badge `1`"
        );
        let second_key = alt_keys
            .iter()
            .find(|k| k.ends_with(&format!("-{second_id}")))
            .unwrap_or_else(|| {
                panic!("P-034: expected sidebar Alt badge for second session {second_id}; got {alt_keys:?}")
            });
        assert_eq!(
            text_inside_key(&rt, second_key),
            "2",
            "P-034: second shortcut session must show badge `2`"
        );

        // Top-bar tabs also highlight the Alt number badge.
        assert_eq!(
            text_inside_key(&rt, &format!("session-tab-alt-num-{first_id}")),
            "1",
            "P-034: top-bar tab #1 must show Alt badge `1`"
        );
        assert_eq!(
            text_inside_key(&rt, &format!("session-tab-alt-num-{second_id}")),
            "2",
            "P-034: top-bar tab #2 must show Alt badge `2`"
        );

        // Releasing Alt hides the badges again.
        rt.physical_observation(PhysicalInput::Modifiers(Mods::NONE));
        step_frames(&mut rt, &mut clock, 4);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("sess-alt-num-"))),
            "P-034: releasing Alt must hide sidebar Alt badges"
        );

        // Window focus loss while Alt is held also clears the badges.
        rt.physical_observation(PhysicalInput::Modifiers(Mods::ALT));
        step_frames(&mut rt, &mut clock, 3);
        assert!(
            has_live_key(&rt, &format!("session-tab-alt-num-{first_id}")),
            "P-034: Alt re-hold must show badge again"
        );
        rt.window_focus(false);
        step_frames(&mut rt, &mut clock, 3);
        assert!(
            !has_live_key(&rt, &format!("session-tab-alt-num-{first_id}")),
            "P-034: window blur must clear Alt badges"
        );
    }

    #[test]
    fn b225c_p034_alt_held_shows_badges() {
        p034_alt_badges_scenario();
    }

    fn multi_hunk_patch(path: &str) -> String {
        let mut lines = vec![
            format!("diff --git a/{path} b/{path}"),
            format!("--- a/{path}"),
            format!("+++ b/{path}"),
            "@@ -1,34 +1,34 @@".to_string(),
            " fn h1_start() {}".to_string(),
            "-let a = 1;".to_string(),
            "+let a = 2;".to_string(),
        ];
        for i in 0..32 {
            lines.push(format!(" // spacer_one_{i}"));
        }
        lines.push("@@ -80,34 +80,34 @@".to_string());
        lines.push(" fn h2_start() {}".to_string());
        lines.push("-let b = 1;".to_string());
        lines.push("+let b = 2;".to_string());
        for i in 0..32 {
            lines.push(format!(" // spacer_two_{i}"));
        }
        lines.push(String::new());
        lines.join("\n")
    }

    fn diff_scroll_y(rt: &Runtime<DesktopState>) -> f64 {
        let all = rt.elements();
        let host_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("changes-diff-host"))
            .expect("changes-diff-host must be mounted");
        let mut stack = vec![host_idx];
        while let Some(idx) = stack.pop() {
            if all[idx].key.as_deref() == Some("scroll")
                && let Some((_, y)) = rt.scroll_offset_f64(&all[idx].path)
            {
                return y;
            }
            for (ci, child) in all.iter().enumerate() {
                if !child.exiting && child.parent == Some(idx) {
                    stack.push(ci);
                }
            }
        }
        panic!("changes-diff-host must have a live `scroll` container")
    }

    #[inline(never)]
    fn p035_changes_keys_scenario() {
        let mut rt = build_app(demo_cfg("diff")).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        let cid = rt.state.app.active_session.expect("diff scene has active session");
        let patch0 = multi_hunk_patch("src/alpha.rs");
        let patch1 = multi_hunk_patch("src/beta.rs");
        rt.update(move |s, _| {
            s.app.inspector = InspectorTab::Changes;
            s.app.diff_layout = DiffLayout::Auto;
            if let Some(room) = s.app.rooms.get_mut(&cid) {
                room.changes = Some(ChangesResponse {
                    repo: Some(RepoMeta {
                        root: "/tmp/demo".into(),
                        branch: Some("main".into()),
                        head: Some("abc".into()),
                    }),
                    files: vec![
                        ChangedFile {
                            path: "src/alpha.rs".into(),
                            kind: "modified".into(),
                            added: Some(2),
                            removed: Some(2),
                            by_pi: true,
                            ..ChangedFile::default()
                        },
                        ChangedFile {
                            path: "src/beta.rs".into(),
                            kind: "modified".into(),
                            added: Some(2),
                            removed: Some(2),
                            by_pi: true,
                            ..ChangedFile::default()
                        },
                    ],
                    more: 0,
                    ..ChangesResponse::default()
                });
                room.selected_diff_path = Some("src/alpha.rs".into());
            }
            s.apply_backend_event(BackendEvent::Server(ServerEvent::DiffLoaded {
                conversation_id: cid,
                path: "src/alpha.rs".into(),
                patch: patch0,
            }));
            s.sync_diff_state();
            s.bump_changes_ui();
        });
        step_frames(&mut rt, &mut clock, 6);

        let y0 = diff_scroll_y(&rt);
        // `n` moves to first/next change hunk; pressing twice scrolls down to hunk 2.
        rt.key(KeyEvent {
            key: Key::Text("n".into()),
            mods: Mods::NONE,
        });
        step_frames(&mut rt, &mut clock, 6);
        rt.key(KeyEvent {
            key: Key::Text("n".into()),
            mods: Mods::NONE,
        });
        step_frames(&mut rt, &mut clock, 6);
        let y_after_n = diff_scroll_y(&rt);
        assert!(
            y_after_n > y0 + 20.0,
            "P-035: pressing `n` must scroll to the next change hunk (y0={y0:.1}, after={y_after_n:.1})"
        );

        // `p` moves back to the previous change hunk.
        rt.key(KeyEvent {
            key: Key::Text("p".into()),
            mods: Mods::NONE,
        });
        step_frames(&mut rt, &mut clock, 6);
        let y_after_p = diff_scroll_y(&rt);
        assert!(
            y_after_p < y_after_n - 10.0,
            "P-035: pressing `p` must scroll back to the previous change hunk (after_n={y_after_n:.1}, after_p={y_after_p:.1})"
        );

        // Pressing `n` past the last hunk of file 0 advances to file 1 (`src/beta.rs`).
        rt.key(KeyEvent {
            key: Key::Text("n".into()),
            mods: Mods::NONE,
        });
        step_frames(&mut rt, &mut clock, 4);
        rt.key(KeyEvent {
            key: Key::Text("n".into()),
            mods: Mods::NONE,
        });
        step_frames(&mut rt, &mut clock, 4);
        assert_eq!(
            rt.state
                .app
                .active_room()
                .and_then(|r| r.selected_diff_path.as_deref()),
            Some("src/beta.rs"),
            "P-035: `n` past the last hunk must advance to the next changed file"
        );
        rt.update(move |s, _| {
            s.apply_backend_event(BackendEvent::Server(ServerEvent::DiffLoaded {
                conversation_id: cid,
                path: "src/beta.rs".into(),
                patch: patch1,
            }));
        });
        step_frames(&mut rt, &mut clock, 4);

        // `s` cycles diff layout: Auto -> Split -> Unified -> Auto.
        assert_eq!(rt.state.app.diff_layout, DiffLayout::Auto);
        rt.key(KeyEvent {
            key: Key::Text("s".into()),
            mods: Mods::NONE,
        });
        step_frames(&mut rt, &mut clock, 4);
        assert_eq!(rt.state.app.diff_layout, DiffLayout::Split);
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Split);

        rt.key(KeyEvent {
            key: Key::Text("s".into()),
            mods: Mods::NONE,
        });
        step_frames(&mut rt, &mut clock, 4);
        assert_eq!(rt.state.app.diff_layout, DiffLayout::Unified);
        assert_eq!(rt.state.diff_state.mode(), DiffMode::Unified);

        rt.key(KeyEvent {
            key: Key::Text("s".into()),
            mods: Mods::NONE,
        });
        step_frames(&mut rt, &mut clock, 4);
        assert_eq!(rt.state.app.diff_layout, DiffLayout::Auto);
    }

    #[test]
    fn b225c_p035_n_moves_to_next_change() {
        p035_changes_keys_scenario();
    }

    #[inline(never)]
    fn p037_shortcuts_sheet_at_viewport(vp: (f32, f32), label: &str) {
        let mut rt = build_app(demo_cfg("chat")).headless_runtime(vp, Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| s.open_overlay(Overlay::Shortcuts));
        step_frames(&mut rt, &mut clock, 4);

        let mut seen_ids = std::collections::HashSet::new();
        for entry in SHORTCUT_TABLE {
            assert!(
                seen_ids.insert(entry.key_id),
                "P-037: duplicate key_id `{}` in SHORTCUT_TABLE",
                entry.key_id
            );
            let row_key = format!("shortcut-row-{}", entry.key_id);
            assert!(
                has_live_key(&rt, &row_key),
                "P-037 ({label}): missing rendered row `{row_key}` for {:?}",
                entry.id
            );
            let row_text = text_inside_key(&rt, &row_key);
            assert!(
                row_text.contains(entry.description),
                "P-037 ({label}): row `{row_key}` missing description `{}`; got `{row_text}`",
                entry.description
            );
            let formatted_keys = format_shortcut_keys(entry.keys);
            for part in formatted_keys.split(" or ").flat_map(|s| s.split(" … ")) {
                let token = part.trim();
                assert!(
                    row_text.contains(token),
                    "P-037 ({label}): row `{row_key}` missing chord `{token}`; got `{row_text}`"
                );
            }
        }

        let sheet_text = text_inside_key(&rt, "shortcuts-panel");
        for &group in ShortcutGroup::ALL {
            assert!(
                sheet_text.contains(group.label()),
                "P-037 ({label}): shortcuts sheet missing group `{}`",
                group.label()
            );
        }
        for needle in [
            "Alt ↑",
            "Alt ↓",
            "Alt N",
            "Alt B",
            "Alt A",
            "Alt P",
            "Folder picker",
            "Message box",
            "Changes",
            "n or p",
            "j or k",
            "Send with the other mode",
            "Shift Click",
            "Shift F10",
            "Hold to see session numbers",
            "favorite folder",
        ] {
            let expected = format_shortcut_keys(needle);
            assert!(
                sheet_text.contains(&expected),
                "P-037 ({label}): shortcuts sheet missing `{expected}`; text was:\n{sheet_text}"
            );
        }
        let mod_click = format_shortcut_keys("Mod Click");
        assert!(
            sheet_text.contains(&mod_click),
            "P-037 ({label}): shortcuts sheet missing `{mod_click}`"
        );
        assert!(
            rt.duplicate_keys().is_empty(),
            "P-037 ({label}): duplicate keys: {:?}",
            rt.duplicate_keys()
        );
        assert_no_horizontal_overflow(&rt, "shortcuts-panel", label);
    }

    #[test]
    fn b225c_p037_sheet_lists_every_key_of_the_table() {
        p037_shortcuts_sheet_at_viewport((1440.0, 900.0), "p037-shortcuts-1440");
        p037_shortcuts_sheet_at_viewport((860.0, 560.0), "p037-shortcuts-860");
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

    #[inline(never)]
    fn p014_shift_f10_scenario() {
        let mut rt = build_app(demo_cfg("chat")).headless_runtime((1440.0, 900.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.app.sidebar_folded = false;
            s.app.sidebar_tab = SidebarTab::Recent;
            s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
        });
        step_frames(&mut rt, &mut clock, 4);

        let sess_id = rt
            .state
            .app
            .ordered_sessions_for_shortcuts()
            .first()
            .map(|s| s.id)
            .expect("chat scene has sessions");
        let row_key = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key)
            .find(|k| k.starts_with("sess-main-") && k.ends_with(&format!("-{sess_id}")))
            .expect("sidebar must render focused session row");

        // Focus the session row and press Shift+F10.
        let focus_target = row_key.clone();
        rt.update(move |_, tx| tx.focus(focus_target, true));
        step_frames(&mut rt, &mut clock, 4);
        assert_eq!(
            rt.presented_focus_key(),
            Some(row_key.as_str()),
            "P-014: sidebar row must take keyboard focus"
        );

        rt.key(KeyEvent {
            key: Key::Function(10),
            mods: Mods::SHIFT,
        });
        step_frames(&mut rt, &mut clock, 4);

        assert_eq!(
            rt.state.overlay,
            Some(Overlay::SessionActions {
                session_id: sess_id
            }),
            "P-014: Shift+F10 on a focused session row must open SessionActions"
        );
        let focused_after_f10 = rt
            .presented_focus_key()
            .map(str::to_owned)
            .expect("P-014: focus must move into the SessionActions menu");
        assert!(
            is_descendant_of_key(&rt, &focused_after_f10, "session-actions-panel")
                || focused_after_f10 == "session-actions-panel",
            "P-014: focus `{focused_after_f10}` must sit inside session-actions-panel"
        );

        // Escape closes the menu and returns focus to the session row; Menu (ContextMenu) key reopens it.
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        step_frames(&mut rt, &mut clock, 4);
        assert_eq!(rt.state.overlay, None);
        assert_eq!(
            rt.presented_focus_key(),
            Some(row_key.as_str()),
            "P-014: Escape from SessionActions must return focus to the session row"
        );

        rt.key(KeyEvent {
            key: Key::ContextMenu,
            mods: Mods::NONE,
        });
        step_frames(&mut rt, &mut clock, 4);

        assert_eq!(
            rt.state.overlay,
            Some(Overlay::SessionActions {
                session_id: sess_id
            }),
            "P-014: Menu (ContextMenu) key on a focused session row must open SessionActions"
        );
        let focused_after_menu = rt
            .presented_focus_key()
            .map(str::to_owned)
            .expect("P-014: focus must move into the SessionActions menu on Menu key");
        assert!(
            is_descendant_of_key(&rt, &focused_after_menu, "session-actions-panel")
                || focused_after_menu == "session-actions-panel",
            "P-014: focus `{focused_after_menu}` must sit inside session-actions-panel on Menu key"
        );
    }

    #[test]
    fn b225c_p014_shift_f10_opens_row_menu() {
        p014_shift_f10_scenario();
    }

    #[test]
    fn p148_alt_v_toggles_dictation_and_is_listed_in_shortcuts_sheet() {
        use pp_protocol::types::{HushStatus, LocalModelStatus};
        use rune::PhysicalKeyCode;

        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut rt = build_app(demo_cfg("chat")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        rt.set_key_platform(rune::KeyPlatform::Linux);
        let mut clock = 0.0;
        rt.update(|s, _| {
            s.cmd_tx = Some(tx);
            s.app.demo_mode = false;
            s.on_hush_status_loaded(HushStatus {
                model: LocalModelStatus {
                    state: "ready".into(),
                    detail: "Set up (v0.3.1).".into(),
                    model: "moonshine-base-int8".into(),
                    size_mb: 74,
                    version: Some("0.3.1".into()),
                    latest_version: "0.3.1".into(),
                    update_available: false,
                    update_error: None,
                },
                tier: "lite".into(),
                tiers: Vec::new(),
            });
        });
        step_frames(&mut rt, &mut clock, 4);
        while rx.try_recv().is_ok() {}

        // Alt+V starts dictation in active session composer.
        rt.key_with(
            KeyEvent {
                key: Key::Text("v".into()),
                mods: Mods::ALT,
            },
            PhysicalKeyCode::KeyV,
            Some('v'),
        );
        step_frames(&mut rt, &mut clock, 3);
        assert!(
            rt.state.is_dictating_session(101),
            "P-148: Alt+V must start dictation in the active session composer"
        );
        assert!(
            rx.try_recv()
                .is_ok_and(|c| matches!(c, BackendCommand::StartDictation { .. }))
        );

        // Alt+V again stops dictation cleanly.
        rt.key_with(
            KeyEvent {
                key: Key::Text("v".into()),
                mods: Mods::ALT,
            },
            PhysicalKeyCode::KeyV,
            Some('v'),
        );
        step_frames(&mut rt, &mut clock, 3);
        assert!(
            !rt.state.is_dictating_session(101),
            "P-148: second Alt+V must stop dictation"
        );
        assert!(
            rx.try_recv()
                .is_ok_and(|c| matches!(c, BackendCommand::StopDictation { .. }))
        );

        // With PiP open, Alt+V targets PiP's message box.
        rt.update(|s, _| s.open_inspector(InspectorTab::Pip));
        step_frames(&mut rt, &mut clock, 3);
        while rx.try_recv().is_ok() {}
        rt.key_with(
            KeyEvent {
                key: Key::Text("v".into()),
                mods: Mods::ALT,
            },
            PhysicalKeyCode::KeyV,
            Some('v'),
        );
        step_frames(&mut rt, &mut clock, 3);
        assert!(
            rt.state.is_dictating_pip(),
            "P-148: Alt+V must target PiP's box when PiP is open"
        );

        // Shortcuts sheet lists Alt V.
        rt.update(|s, _| s.open_overlay(Overlay::Shortcuts));
        step_frames(&mut rt, &mut clock, 3);
        assert!(
            has_live_key(&rt, "shortcut-row-alt-dictate"),
            "P-148: Shortcuts sheet must render shortcut-row-alt-dictate"
        );
        let row_text = text_inside_key(&rt, "shortcut-row-alt-dictate");
        assert!(
            row_text.contains("Start or stop dictation") && row_text.contains("Alt V"),
            "P-148: unexpected shortcut row text: {row_text:?}"
        );
    }

    #[test]
    fn assistant_hold_to_talk_shortcut_press_release_and_escape() {
        use crate::app_state::AssistantPhase;
        use pp_protocol::types::HushStatus;
        use rune::{KeyPlatform, PhysicalKeyCode};

        let cases = [
            (KeyPlatform::Linux, Mods::ALT),
            (KeyPlatform::Mac, Mods::ALT),
            (
                KeyPlatform::Windows,
                Mods {
                    ctrl: true,
                    shift: true,
                    ..Mods::NONE
                },
            ),
        ];

        for (platform, default_mods) in cases {
            let (tx, mut rx) = tokio_mpsc::unbounded_channel();
            let mut rt =
                build_app(demo_cfg("chat")).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
            rt.set_key_platform(platform);
            let mut clock = 0.0;
            rt.update(|s, _| {
                s.cmd_tx = Some(tx);
                s.app.demo_mode = false;
                s.app.user.role = "owner".into();
                s.app.server_meta.pip = true;
                let mut hush = HushStatus::default();
                hush.model.state = "ready".into();
                s.on_hush_status_loaded(hush);
            });
            step_frames(&mut rt, &mut clock, 3);
            while rx.try_recv().is_ok() {}

            // Shortcuts sheet renders dynamic Assistant mode row.
            rt.update(|s, _| s.open_overlay(Overlay::Shortcuts));
            step_frames(&mut rt, &mut clock, 3);
            assert!(
                has_live_key(&rt, "shortcut-row-assistant-hold"),
                "{platform:?}: Shortcuts sheet must show Assistant hold-to-talk row"
            );
            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
            });
            step_frames(&mut rt, &mut clock, 2);

            // On Windows, Alt+Space belongs to the window menu and must not open Assistant mode.
            if platform == KeyPlatform::Windows {
                rt.key_with(
                    KeyEvent {
                        key: Key::Text(" ".into()),
                        mods: Mods::ALT,
                    },
                    PhysicalKeyCode::Space,
                    Some(' '),
                );
                step_frames(&mut rt, &mut clock, 2);
                assert_eq!(
                    rt.state.assistant.phase,
                    AssistantPhase::Closed,
                    "Windows: Alt+Space must not open Assistant mode"
                );
            }

            // Press the platform default hold-to-talk shortcut -> opens Assistant mode and listens.
            rt.key_with(
                KeyEvent {
                    key: Key::Text(" ".into()),
                    mods: default_mods,
                },
                PhysicalKeyCode::Space,
                Some(' '),
            );
            step_frames(&mut rt, &mut clock, 2);
            assert_eq!(
                rt.state.assistant.phase,
                AssistantPhase::Listening,
                "{platform:?}: hold-to-talk shortcut must enter Listening"
            );
            let cmds: Vec<BackendCommand> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
            assert!(
                cmds.iter()
                    .any(|c| matches!(c, BackendCommand::StartDictation { .. })),
                "{platform:?}: Hold-to-talk keydown must start Hush dictation: {cmds:?}"
            );

            // Key-up releases the hold and transitions to Transcribing.
            rt.key_up(KeyEvent {
                key: Key::Text(" ".into()),
                mods: default_mods,
            });
            step_frames(&mut rt, &mut clock, 2);
            assert_eq!(
                rt.state.assistant.phase,
                AssistantPhase::Transcribing,
                "{platform:?}: key-up must transition to Transcribing"
            );

            // Escape closes Assistant mode cleanly.
            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
            });
            step_frames(&mut rt, &mut clock, 2);
            assert_eq!(rt.state.assistant.phase, AssistantPhase::Closed);

            // Non-owner cannot open Assistant mode with the hold-to-talk shortcut.
            rt.update(|s, _| {
                s.app.user.role = "viewer".into();
                s.app.server_meta.pip = false;
            });
            rt.key_with(
                KeyEvent {
                    key: Key::Text(" ".into()),
                    mods: default_mods,
                },
                PhysicalKeyCode::Space,
                Some(' '),
            );
            step_frames(&mut rt, &mut clock, 2);
            assert_eq!(rt.state.assistant.phase, AssistantPhase::Closed);
        }
    }
}
