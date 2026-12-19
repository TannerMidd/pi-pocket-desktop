//! CIFIX-1: the app's keys follow the key conventions of each platform, as the web does.
//!
//! The first macOS CI run of PR #1 failed tests that sent Linux keys. These tests set the key
//! platform of the runtime (`Runtime::set_key_platform`), so each one runs on every host:
//!
//! - Select all in a text field is the platform's primary key (`Mods::CMD`: ⌘A on macOS, Ctrl+A
//!   elsewhere). On macOS, Control+A is the AppKit text binding "line start".
//! - On macOS, Control+letter in a text field is a text binding (Control+K deletes to the line
//!   end), not an app shortcut. The web's `mod` on Apple is ⌘ alone (`web/app.js`).
//! - Option+letter on macOS types another character (Option+B types "∫"). The web matches its
//!   Alt shortcuts by `event.code` and lets Option type inside a text field (`web/app.js`,
//!   `altTypes`). The app matches the key's own letter (`Tx::key_base`, `Tx::physical_key`).

use pp_protocol::types::ServerEvent;
use pp_state::{AppAction, InspectorTab};
use rune::{Env, Key, KeyEvent, KeyPlatform, Mods, PhysicalKeyCode, Runtime};

use crate::app_state::DesktopState;
use crate::worker::{BackendEvent, LaunchConfig};

const VIEW: (f32, f32) = (1440.0, 900.0);
const PLATFORMS: [KeyPlatform; 3] = [KeyPlatform::Linux, KeyPlatform::Windows, KeyPlatform::Mac];

/// Ctrl as the Linux and Windows shells report it: `cmd` repeats Ctrl.
const PC_CTRL: Mods = Mods {
    ctrl: true,
    cmd: true,
    ..Mods::NONE
};

/// The demo chat with the app's key handlers, on `platform`.
#[inline(never)]
fn chat(platform: KeyPlatform) -> Runtime<DesktopState> {
    let cfg = LaunchConfig {
        url: None,
        token: None,
        data_dir: None,
        repo_dir: None,
        auto_spawn: false,
        access_mode: None,
        demo_scene: Some("chat".into()),
    };
    let mut rt = crate::build_app(cfg).headless_runtime(VIEW, Env::new(true, 1.0));
    rt.set_key_platform(platform);
    rt.frame(0.0);
    rt.frame(0.25);
    rt
}

fn frames(rt: &mut Runtime<DesktopState>, n: usize) {
    for i in 0..n {
        rt.frame(0.5 + i as f64 * 0.016);
    }
}

fn blur(rt: &mut Runtime<DesktopState>) {
    rt.update(|_, tx| tx.blur());
    frames(rt, 2);
    assert!(!rt.state.composer_edit.focused, "no text field may have focus");
}

fn focus_composer(rt: &mut Runtime<DesktopState>) {
    rt.update(|_, tx| tx.focus_in("composer-card", "input", false));
    frames(rt, 4);
    assert!(rt.state.composer_edit.focused, "the composer must have focus");
}

/// Option+`letter` (or Alt+`letter`) as `platform`'s shell sends it: on macOS the text is the
/// character Option types (`typed`), with the key's own letter as its base.
fn alt_letter(rt: &mut Runtime<DesktopState>, platform: KeyPlatform, letter: char, typed: &str) {
    let text = if platform == KeyPlatform::Mac {
        typed.to_string()
    } else {
        letter.to_string()
    };
    let code = match letter {
        'a' => PhysicalKeyCode::KeyA,
        'b' => PhysicalKeyCode::KeyB,
        'e' => PhysicalKeyCode::KeyE,
        other => panic!("no key code for {other:?} in this test"),
    };
    rt.key_with(
        KeyEvent {
            key: Key::Text(text),
            mods: Mods::ALT,
        },
        code,
        Some(letter),
    );
    frames(rt, 2);
}

#[inline(never)]
fn option_letter_opens_its_panel(platform: KeyPlatform) {
    let mut rt = chat(platform);
    blur(&mut rt);
    alt_letter(&mut rt, platform, 'b', "∫");
    assert_eq!(
        rt.state.app.inspector,
        InspectorTab::Browser,
        "{platform:?}: Alt+B outside a text field must open the browser panel"
    );
    alt_letter(&mut rt, platform, 'a', "å");
    assert!(
        rt.state.is_pip_shown() && rt.state.pip_float.open,
        "{platform:?}: Alt+A outside a text field must open PiP"
    );
    // Floating PiP autofocuses its composer input; blur before testing the next outside-input key.
    blur(&mut rt);
    alt_letter(&mut rt, platform, 'e', "´");
    assert_eq!(
        rt.state.app.inspector,
        InspectorTab::Changes,
        "{platform:?}: Alt+E outside a text field must open the files and changes"
    );
}

/// Option+B on a Mac keyboard types "∫": the shortcut must match the key, not the character.
#[test]
fn cifix1_alt_letter_shortcuts_match_the_key_on_every_platform() {
    for platform in PLATFORMS {
        option_letter_opens_its_panel(platform);
    }
}

#[inline(never)]
fn alt_letter_in_the_composer(platform: KeyPlatform) {
    let mut rt = chat(platform);
    focus_composer(&mut rt);
    let before = rt.state.app.inspector;
    alt_letter(&mut rt, platform, 'b', "∫");
    if platform == KeyPlatform::Mac {
        assert_eq!(
            rt.state.app.inspector, before,
            "macOS: Option+B in the message box types, as the web's `altTypes`"
        );
        assert!(
            rt.state.composer_edit.text.contains('∫'),
            "macOS: Option+B must type its character into the message box, got {:?}",
            rt.state.composer_edit.text
        );
    } else {
        assert_eq!(
            rt.state.app.inspector,
            InspectorTab::Browser,
            "{platform:?}: Alt+B in the message box is the browser panel's shortcut"
        );
        assert!(
            !rt.state.composer_edit.text.contains('b'),
            "{platform:?}: Alt+B must not type into the message box"
        );
    }
}

#[test]
fn cifix1_alt_letter_in_the_message_box_follows_the_platform() {
    for platform in PLATFORMS {
        alt_letter_in_the_composer(platform);
    }
}

/// What the app shows, to see that a key ran no shortcut.
fn shown(rt: &Runtime<DesktopState>) -> String {
    format!(
        "launcher {} overlay {:?} modal {:?} folded {} inspector {:?}",
        rt.state.app.launcher_open,
        rt.state.overlay,
        rt.state.app.active_modal,
        rt.state.app.sidebar_folded,
        rt.state.app.inspector
    )
}

#[inline(never)]
fn mac_control_letter_is_a_text_binding(letter: char) {
    let mut rt = chat(KeyPlatform::Mac);
    focus_composer(&mut rt);
    let before = shown(&rt);
    rt.key(KeyEvent {
        key: Key::Text(letter.to_string()),
        mods: Mods::CTRL,
    });
    frames(&mut rt, 2);
    assert_eq!(
        shown(&rt),
        before,
        "macOS: Control+{letter} in the message box is a text binding, not an app shortcut"
    );
}

#[inline(never)]
fn primary_k_opens_the_launcher(platform: KeyPlatform) {
    let mut rt = chat(platform);
    focus_composer(&mut rt);
    // On a Linux host, `cmd` with `logo` reads as Control+⌘ on the Mac platform: a test sends ⌘
    // as the bare `cmd` (`Mods::CMD`), which every platform reads as its primary key.
    let mods = if platform == KeyPlatform::Mac {
        Mods::CMD
    } else {
        PC_CTRL
    };
    rt.key(KeyEvent {
        key: Key::Command('k'),
        mods,
    });
    frames(&mut rt, 2);
    assert!(
        rt.state.app.launcher_open,
        "{platform:?}: the primary key + K must open the launcher from the message box"
    );
}

/// On macOS the app's Mod is ⌘: Control+K, +F, +B, +N and +R stay with the text field.
#[test]
fn cifix1_mod_is_command_on_macos_and_ctrl_elsewhere() {
    for letter in ['k', 'f', 'b', 'n', 'r'] {
        mac_control_letter_is_a_text_binding(letter);
    }
    for platform in PLATFORMS {
        primary_k_opens_the_launcher(platform);
    }
}

#[inline(never)]
fn select_all_replaces_the_url(platform: KeyPlatform, mods: Mods) -> String {
    let (cmd_tx, _cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, false);
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "ta".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st.run_named_action("connect");
    assert_eq!(st.connect_url_edit.text, "http://127.0.0.1:4001");
    let mut rt = Runtime::new(st, crate::ui::render_root, (900.0, 720.0), Env::new(true, 1.0));
    rt.set_key_platform(platform);
    rt.frame(0.0);
    rt.frame(0.5);
    rt.click_by_role_in("connect-scroll", "textbox", "http://127.0.0.1:8787");
    rt.frame(1.0);
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods,
    });
    rt.key(KeyEvent {
        key: Key::Text("http://127.0.0.1:4002".into()),
        mods: Mods::NONE,
    });
    rt.frame(1.5);
    rt.state.connect_url_edit.text.clone()
}

/// `Mods::CMD` is the primary key of every platform: the tests use it for select all.
#[test]
fn cifix1_primary_a_selects_all_on_every_platform() {
    for platform in PLATFORMS {
        assert_eq!(
            select_all_replaces_the_url(platform, Mods::CMD),
            "http://127.0.0.1:4002",
            "{platform:?}: the primary key + A must select the whole field"
        );
    }
    // The cause of the first macOS failures: Control+A is "line start" in a macOS text field.
    assert_eq!(
        select_all_replaces_the_url(KeyPlatform::Mac, Mods::CTRL),
        "http://127.0.0.1:4002http://127.0.0.1:4001",
        "macOS: Control+A moves to the line start, as AppKit does"
    );
}

/// The app's Mod key for each platform, as the web's `mod` in `web/app.js`.
#[test]
fn cifix1_mod_held_follows_the_platform() {
    use crate::keys::mod_held;

    for platform in PLATFORMS {
        assert!(mod_held(Mods::CMD, platform), "{platform:?}: the primary key is Mod");
        assert!(!mod_held(Mods::ALT, platform), "{platform:?}: Alt is no Mod");
        assert!(!mod_held(Mods::NONE, platform), "{platform:?}: no key is no Mod");
    }
    assert!(mod_held(Mods::CTRL, KeyPlatform::Linux), "Linux: Ctrl is Mod");
    assert!(mod_held(Mods::CTRL, KeyPlatform::Windows), "Windows: Ctrl is Mod");
    assert!(
        !mod_held(Mods::CTRL, KeyPlatform::Mac),
        "macOS: Control is no Mod (it is a text binding)"
    );
    assert!(mod_held(PC_CTRL, KeyPlatform::Linux), "Linux: the shell's Ctrl is Mod");
}
