//! T-74: where focus goes when a dialog or sheet closes, and the controls that open them.
//!
//! - SH-02: focus goes back to the control that opened the dialog when that control can take
//!   focus (web: `web/sheets.js` gives focus back to `document.activeElement` of the open). When
//!   nothing had focus (a pointer opener that takes no focus, a shortcut with nothing focused),
//!   focus goes to the composer when a session is open. Each SW-I row has a test here.
//! - X-189: the overlay helpers make named, focusable buttons.
//! - X-195: the status-line pills are keyboard buttons (Tab stops that take focus on a press).

use pp_state::ActiveModal;
use rune::{A11yAuditRule, Env, Key, KeyEvent, Mods, Runtime};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app_state::{DesktopState, Overlay};
use crate::worker::BackendCommand;

const VIEW: (f32, f32) = (1280.0, 800.0);
const TYPED: &str = "abc";

/// A live (not demo) chat on a connected server, with an owner who sees every menu row.
fn chat_state() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.server_url = "https://pocket.example.test".into();
    st.app.connection = pp_state::ConnectionStatus::Connected {
        url: st.app.server_url.clone(),
    };
    st.app.user.id = "u-me".into();
    st.app.user.role = "owner".into();
    (st, rx)
}

struct Rig {
    rt: Runtime<DesktopState>,
    clock: f64,
    _rx: UnboundedReceiver<BackendCommand>,
}

impl Rig {
    #[inline(never)]
    fn chat() -> Self {
        let (st, rx) = chat_state();
        let rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut rig = Rig {
            rt,
            clock: 0.0,
            _rx: rx,
        };
        rig.frames(4);
        rig
    }

    /// [`Rig::chat`] on Home: no session is open.
    #[inline(never)]
    fn home() -> Self {
        let (mut st, rx) = chat_state();
        st.app.active_session = None;
        let rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut rig = Rig {
            rt,
            clock: 0.0,
            _rx: rx,
        };
        rig.frames(4);
        rig
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.clock += 0.25;
            self.rt.frame(self.clock);
        }
    }

    fn key(&mut self, key: Key) {
        self.rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        self.frames(6);
    }

    /// A shortcut as the window's key handler gets it (the test runtime has no `on_key`).
    fn shortcut(&mut self, key: &str, mods: Mods) {
        let ev = KeyEvent {
            key: Key::Text(key.into()),
            mods,
        };
        self.rt.update(move |s, tx| {
            assert!(crate::keys::on_key(s, &ev, tx), "the shortcut must run");
        });
        self.frames(6);
    }

    fn click(&mut self, key: &str) {
        self.rt.click(key);
        self.frames(6);
    }

    fn live(&self, key: &str) -> Option<rune::ElementInfo> {
        self.rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    /// The first live key that starts with `prefix` (keys of the top bar carry the session id).
    fn key_with_prefix(&self, prefix: &str) -> String {
        self.rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key)
            .find(|k| k.starts_with(prefix))
            .unwrap_or_else(|| panic!("no live element with a key that starts with `{prefix}`"))
    }

    fn focus(&self) -> Option<String> {
        self.rt.presented_focus_key().map(str::to_owned)
    }

    fn focus_composer(&mut self) {
        self.rt
            .update(|_, tx| tx.focus_in("composer-card", "input", false));
        self.frames(4);
        assert!(self.rt.state.composer_edit.focused, "the composer must have focus");
    }

    fn no_dialog(&self) -> bool {
        self.rt.state.app.active_modal.is_none()
            && self.rt.state.overlay.is_none()
            && !self.rt.state.app.launcher_open
    }

    /// Types 3 letters and says where they went: `composer`, `sidebar search`, or `nowhere`.
    fn type_letters(&mut self) -> &'static str {
        let before_search = self.rt.state.sidebar_search_edit.text.clone();
        self.rt.key(KeyEvent {
            key: Key::Text(TYPED.into()),
            mods: Mods::NONE,
        });
        self.frames(2);
        if self.rt.state.composer_edit.text.contains(TYPED) {
            "composer"
        } else if self.rt.state.sidebar_search_edit.text != before_search {
            "sidebar search"
        } else {
            "nowhere"
        }
    }

    /// SH-02 rule: after a close, the opener has focus when it can take focus, else the composer.
    fn assert_focus_back(&mut self, opener: &str, label: &str) {
        assert!(self.no_dialog(), "{label}: the dialog must be closed");
        let opener_takes_focus = self.live(opener).is_some_and(|e| e.focusable);
        if opener_takes_focus {
            assert_eq!(
                self.focus().as_deref(),
                Some(opener),
                "SH-02 {label}: focus must go back to the opener `{opener}`"
            );
            assert_ne!(
                self.type_letters(),
                "sidebar search",
                "SH-02 {label}: typed text must not go into the sidebar search"
            );
        } else {
            assert!(
                self.rt.state.composer_edit.focused,
                "SH-02 {label}: `{opener}` takes no focus, so the composer must get it; focus = {:?}",
                self.focus()
            );
            assert_eq!(
                self.type_letters(),
                "composer",
                "SH-02 {label}: typed text must go into the composer"
            );
        }
    }
}

// ── SH-02: one test for each row of the SW-I table (issues/SWEEP-SW-I.md §5) ─────────────────

#[test]
fn t74_sh02_swi_connect_click_then_escape() {
    let mut rig = Rig::chat();
    rig.click("status-connection-pill");
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::Connect));
    rig.key(Key::Escape);
    rig.assert_focus_back("status-connection-pill", "Connect, click, Escape");
}

#[test]
fn t74_sh02_swi_connect_click_then_close_button() {
    let mut rig = Rig::chat();
    rig.click("status-connection-pill");
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::Connect));
    rig.click("modal-close-Connect to Pi Pocket Server");
    rig.assert_focus_back("status-connection-pill", "Connect, click, Close");
}

fn click_menu_row(rig: &mut Rig, row: &str) {
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::SessionMenu));
    if row == "smenu-act-providers" {
        rig.rt.update(|s, _| crate::ui::overlays::filter_menu(s, "Providers"));
        rig.frames(3);
    }
    rig.click(row);
}

#[inline(never)]
fn menu_then_sheet(row: &str, modal: ActiveModal, close_key: Option<&str>, label: &str) {
    let mut rig = Rig::chat();
    let menu = rig.key_with_prefix("topbar-menu-");
    rig.click(&menu);
    click_menu_row(&mut rig, row);
    assert_eq!(rig.rt.state.app.active_modal, Some(modal), "{label}: the sheet opens");
    match close_key {
        Some(close) => rig.click(close),
        None => rig.key(Key::Escape),
    }
    rig.assert_focus_back(&menu, label);
}

#[test]
fn t74_sh02_swi_server_settings_from_menu() {
    menu_then_sheet(
        "smenu-act-settings",
        ActiveModal::Settings,
        None,
        "Server Settings, Menu, Escape",
    );
    menu_then_sheet(
        "smenu-act-settings",
        ActiveModal::Settings,
        Some("settings-workspace-back"),
        "Server Settings, Menu, Close",
    );
}

#[test]
fn t74_sh02_swi_providers_from_menu() {
    menu_then_sheet(
        "smenu-act-providers",
        ActiveModal::Providers,
        None,
        "Providers, Menu, Escape",
    );
    menu_then_sheet(
        "smenu-act-providers",
        ActiveModal::Providers,
        Some("providers-close"),
        "Providers, Menu, Close",
    );
}

#[test]
fn close_updates_returns_focus_to_the_menu_opener() {
    for home in [false, true] {
        let mut rig = if home { Rig::home() } else { Rig::chat() };
        let opener = if home {
            "home-top-menu".to_string()
        } else {
            rig.key_with_prefix("topbar-menu-")
        };
        rig.click(&opener);
        rig.click("session-menu-updates");
        assert_eq!(rig.rt.state.overlay, Some(crate::app_state::Overlay::Updates));
        if home {
            rig.click("updates-close");
        } else {
            rig.key(Key::Escape);
        }
        rig.assert_focus_back(&opener, "Menu → Updates");
    }
}

#[test]
fn t74_sh02_swi_model_picker_click_then_escape() {
    let mut rig = Rig::chat();
    rig.click("composer-model-chip");
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
    rig.key(Key::Escape);
    rig.assert_focus_back("composer-model-chip", "Model picker, click, Escape");
}

#[test]
fn t74_sh02_swi_find_click_then_escape() {
    let mut rig = Rig::chat();
    let find = rig.key_with_prefix("topbar-find-");
    rig.click(&find);
    assert_eq!(rig.rt.state.overlay, Some(Overlay::Find));
    rig.key(Key::Escape);
    rig.assert_focus_back(&find, "Find, click, Escape");
}

#[inline(never)]
fn shortcut_from_composer(
    key: &str,
    mods: Mods,
    open: fn(&DesktopState) -> bool,
    close_key: Option<&str>,
    label: &str,
) {
    let mut rig = Rig::chat();
    rig.focus_composer();
    rig.shortcut(key, mods);
    assert!(open(&rig.rt.state), "{label}: the dialog opens");
    assert!(!rig.rt.state.composer_edit.focused, "{label}: the dialog takes focus");
    match close_key {
        Some(close) => rig.click(close),
        None => rig.key(Key::Escape),
    }
    assert!(rig.no_dialog(), "{label}: the dialog must be closed");
    assert!(
        rig.rt.state.composer_edit.focused,
        "SH-02 {label}: focus must go back to the composer; focus = {:?}",
        rig.focus()
    );
    assert_eq!(rig.type_letters(), "composer", "SH-02 {label}");
}

#[test]
fn t74_sh02_swi_find_ctrl_f_from_composer() {
    let ctrl = Mods {
        ctrl: true,
        cmd: true,
        ..Mods::NONE
    };
    let find_open = |s: &DesktopState| s.overlay == Some(Overlay::Find);
    shortcut_from_composer("f", ctrl, find_open, None, "Find, Ctrl+F, Escape");
    shortcut_from_composer(
        "f",
        ctrl,
        find_open,
        Some("modal-close-Find in Session"),
        "Find, Ctrl+F, Close",
    );
}

#[test]
fn t74_sh02_swi_new_session_click_then_escape() {
    let mut rig = Rig::chat();
    rig.click("sidebar-new-session");
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::NewSession));
    rig.key(Key::Escape);
    rig.assert_focus_back("sidebar-new-session", "New Session, click, Escape");
}

#[test]
fn t74_sh02_swi_new_session_alt_n_from_composer() {
    let alt = Mods {
        alt: true,
        ..Mods::NONE
    };
    let new_open = |s: &DesktopState| s.app.active_modal == Some(ActiveModal::NewSession);
    shortcut_from_composer("n", alt, new_open, None, "New Session, Alt+N, Escape");
    shortcut_from_composer(
        "n",
        alt,
        new_open,
        Some("modal-close-New Session"),
        "New Session, Alt+N, Close",
    );
}

// ── SH-02: the brief's tests ──────────────────────────────────────────────────────────────────

/// A sheet (`modal_shell`) that a focused opener opens gives focus back to it: the context
/// meter of the status line opens the Context sheet.
#[test]
fn t74_sh02_sheet_close_returns_focus_to_opener() {
    let mut rig = Rig::chat();
    let opener = "status-context-meter";
    assert!(rig.live(opener).is_some(), "the chat shows the context meter");

    // Pointer: the press gives the pill focus, so focus goes back to it.
    rig.click(opener);
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::ContextInfo));
    assert_ne!(rig.focus().as_deref(), Some(opener), "the sheet takes focus");
    rig.key(Key::Escape);
    assert_eq!(rig.rt.state.app.active_modal, None);
    assert_eq!(
        rig.focus().as_deref(),
        Some(opener),
        "SH-02: Escape gives focus back to the pill that opened the sheet"
    );

    // Keyboard: Return on the focused pill opens the sheet; its Close button gives focus back.
    rig.key(Key::Enter);
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::ContextInfo));
    rig.click("ctx-enhanced-close");
    assert_eq!(rig.rt.state.app.active_modal, None);
    assert_eq!(
        rig.focus().as_deref(),
        Some(opener),
        "SH-02: Close gives focus back to the pill that opened the sheet"
    );
    assert_eq!(rig.type_letters(), "nowhere", "a button takes no text");
}

/// A shortcut with nothing focused: focus goes to the composer when the dialog closes.
#[test]
fn t74_sh02_shortcut_opened_dialog_returns_focus_to_composer() {
    let mut rig = Rig::chat();
    rig.rt.update(|_, tx| tx.blur());
    rig.frames(2);
    assert_eq!(rig.focus(), None, "nothing has focus");
    rig.shortcut(
        "f",
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::NONE
        },
    );
    assert_eq!(rig.rt.state.overlay, Some(Overlay::Find));
    rig.key(Key::Escape);
    assert!(rig.no_dialog());
    assert!(
        rig.rt.state.composer_edit.focused,
        "SH-02: with no opener, focus goes to the composer; focus = {:?}",
        rig.focus()
    );
    assert_eq!(rig.type_letters(), "composer");
}

// ── X-189: the overlay helpers ────────────────────────────────────────────────────────────────

#[test]
fn t74_x189_overlay_close_button_has_name_and_focus() {
    let mut rig = Rig::chat();
    rig.rt.update(|s, _| s.app.active_modal = Some(ActiveModal::Connect));
    rig.frames(4);
    let close = rig
        .live("modal-close-Connect to Pi Pocket Server")
        .expect("X-189: the close button of `modal_header_with_icon` has a key");
    assert_eq!(close.role, "button", "X-189: the close button has role button");
    assert!(close.focusable, "X-189: the close button takes focus");
    assert_eq!(
        close.accessible_name.or(close.label).as_deref(),
        Some("Close"),
        "X-189: the close button is named Close"
    );

    // The Tab order reaches it, and Return on it closes the dialog.
    let mut reached = false;
    for _ in 0..30 {
        rig.key(Key::Tab);
        if rig.focus().as_deref() == Some("modal-close-Connect to Pi Pocket Server") {
            reached = true;
            break;
        }
    }
    assert!(reached, "X-189: Tab reaches the close button; focus = {:?}", rig.focus());
    rig.key(Key::Enter);
    assert_eq!(rig.rt.state.app.active_modal, None, "X-189: Return on Close closes it");
}

/// Unnamed controls and controls that take focus without a role, in a dialog that uses the
/// helpers of `ui/overlays/widgets.rs`.
fn helper_dialog_bad_controls(modal: ActiveModal) -> Vec<String> {
    let mut rig = Rig::chat();
    rig.rt.update(move |s, _| s.app.active_modal = Some(modal));
    rig.frames(4);
    rig.rt
        .a11y_audit()
        .into_iter()
        .filter(|i| {
            matches!(
                i.rule,
                A11yAuditRule::UnnamedControl | A11yAuditRule::FocusRoleMismatch
            )
        })
        .map(|i| format!("{i:?}"))
        .collect()
}

#[test]
fn t74_x189_helper_dialogs_have_no_unnamed_controls() {
    for modal in [ActiveModal::Connect, ActiveModal::Shortcuts, ActiveModal::NewSession] {
        let bad = helper_dialog_bad_controls(modal);
        assert!(
            bad.is_empty(),
            "X-189: {modal:?} has {} unnamed or role-less controls: {bad:#?}",
            bad.len()
        );
    }
}

#[test]
fn t74_x189_helper_buttons_are_named_keyboard_buttons() {
    let mut rig = Rig::chat();
    rig.rt.update(|s, _| s.app.active_modal = Some(ActiveModal::Connect));
    rig.frames(4);
    for (key, name) in [
        ("connect-submit", "Connect"),
        ("connect-start-local", "Start Local Pi Pocket Server"),
    ] {
        let el = rig
            .live(key)
            .unwrap_or_else(|| panic!("the Connect dialog shows `{key}`"));
        assert_eq!(el.role, "button", "X-189: `{key}` has role button");
        assert!(el.focusable, "X-189: `{key}` takes focus");
        assert_eq!(
            el.accessible_name.or(el.label).as_deref(),
            Some(name),
            "X-189: `{key}` is named"
        );
    }
}

// ── X-195: the status-line pills ──────────────────────────────────────────────────────────────

#[test]
fn t74_x195_status_pills_are_tab_stops() {
    let mut rig = Rig::chat();
    let pills: Vec<rune::ElementInfo> = rig
        .rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "button")
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("status-")))
        .collect();
    let keys: Vec<String> = pills.iter().filter_map(|e| e.key.clone()).collect();
    assert!(
        keys.iter().any(|k| k == "status-context-meter")
            && keys.iter().any(|k| k == "status-shortcuts"),
        "the chat shows the context meter and the shortcuts button: {keys:?}"
    );
    for pill in &pills {
        assert!(
            pill.focusable,
            "X-195: the status pill `{}` must be a Tab stop",
            pill.key.as_deref().unwrap_or_default()
        );
    }

    // Tab reaches each pill.
    let mut seen = std::collections::HashSet::new();
    for _ in 0..120 {
        rig.key(Key::Tab);
        if let Some(k) = rig.focus() {
            seen.insert(k);
        }
    }
    for k in &keys {
        assert!(seen.contains(k), "X-195: Tab must reach `{k}`; reached {seen:?}");
    }

    // A press gives the pill focus (a dialog that it opens can give focus back to it).
    rig.click("status-shortcuts");
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::Shortcuts));
    rig.key(Key::Escape);
    assert_eq!(rig.focus().as_deref(), Some("status-shortcuts"));
}


/// SH-02 with T-26: Home's Menu button takes focus. A sheet that a row of the Session Menu opens
/// gives focus back to the Menu button (the menu closes as the sheet opens in its place).
#[test]
fn t74_sh02_home_menu_then_sheet_returns_focus_to_menu_button() {
    for (row, modal, close) in [
        ("smenu-act-settings", ActiveModal::Settings, None),
        ("smenu-act-providers", ActiveModal::Providers, Some("providers-close")),
    ] {
        let mut rig = Rig::home();
        assert!(rig.live("home-top-menu").is_some_and(|e| e.focusable));
        rig.click("home-top-menu");
        click_menu_row(&mut rig, row);
        assert_eq!(rig.rt.state.app.active_modal, Some(modal), "{row}: the sheet opens");
        match close {
            Some(close) => rig.click(close),
            None => rig.key(Key::Escape),
        }
        assert!(rig.no_dialog(), "{row}: the sheet closes");
        assert_eq!(
            rig.focus().as_deref(),
            Some("home-top-menu"),
            "SH-02 {row}: focus goes back to the Home Menu button"
        );
        assert_eq!(rig.type_letters(), "nowhere", "{row}: a button takes no text");
    }
}
