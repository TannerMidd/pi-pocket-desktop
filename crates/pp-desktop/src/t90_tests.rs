//! T-90: dialog accessibility, rest of T-74.
//!
//! - X-200: `modal_close_button` in `ui/overlays_parity/widgets.rs` is a named keyboard button
//!   with a kit focus ring (Tab stop, Return and Space activation).
//! - X-201: `new-session-star-cwd` and `fav-dir-rm-*` in the New Session dialog are named
//!   keyboard buttons (`"Star this folder"` / `"Unstar this folder"`,
//!   `"Remove <folder> from favorites"`), with no skips in the a11y audit.
//! - X-202: own-root menus (`composer-send-mode-menu` and `settings-default-model-modal-panel`)
//!   follow the T-74 composer fallback when nothing had focus before they opened.
//! - X-205: Connect follows the T-74 rule — returns focus to its opener (e.g. composer or
//!   `status-connection-pill`), or to the composer when a session is open and nothing had focus.

use pp_state::ActiveModal;
use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::build_kit_cached_for_state;
use crate::worker::BackendCommand;

const VIEW: (f32, f32) = (1280.0, 800.0);
const TYPED: &str = "abc";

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

fn color_close(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() < 0.02
        && (a.g - b.g).abs() < 0.02
        && (a.b - b.b).abs() < 0.02
        && (a.a - b.a).abs() < 0.02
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

    fn focus(&self) -> Option<String> {
        self.rt.presented_focus_key().map(str::to_owned)
    }

    fn focus_composer(&mut self) {
        self.rt
            .update(|_, tx| tx.focus_in("composer-card", "input", false));
        self.frames(4);
        assert!(self.rt.state.composer_edit.focused, "the composer must have focus");
    }

    fn blur(&mut self) {
        self.rt.update(|_, tx| tx.blur());
        self.frames(2);
        assert_eq!(self.focus(), None, "nothing should have focus");
    }

    fn no_dialog(&self) -> bool {
        self.rt.state.app.active_modal.is_none()
            && self.rt.state.overlay.is_none()
            && !self.rt.state.app.launcher_open
    }

    fn has_kit_focus_ring(&mut self, ring_color: Color) -> bool {
        self.clock += 0.25;
        let snap = self.rt.frame_snapshot(self.clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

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
}

struct DefaultModelPickerReset;
impl DefaultModelPickerReset {
    fn new() -> Self {
        Self
    }
}

// ── X-200: parity modal close button ──────────────────────────────────────────────────────────

#[inline(never)]
fn assert_parity_close_button(overlay: Overlay, close_key: &str, close_with_space: bool) {
    let mut rig = Rig::chat();
    let ring_color = build_kit_cached_for_state(&rig.rt.state).c.border_focus;
    let overlay_to_open = overlay.clone();
    rig.rt.update(move |s, _| s.overlay = Some(overlay_to_open));
    rig.frames(4);

    let close = rig
        .live(close_key)
        .unwrap_or_else(|| panic!("X-200: parity overlay `{overlay:?}` must show `{close_key}`"));
    assert_eq!(close.role, "button", "X-200: `{close_key}` must have role button");
    assert!(close.focusable, "X-200: `{close_key}` must be focusable");
    assert_eq!(
        close.accessible_name.or(close.label).as_deref(),
        Some("Close"),
        "X-200: `{close_key}` must be named Close"
    );

    let bad: Vec<String> = rig
        .rt
        .a11y_audit()
        .into_iter()
        .filter(|i| {
            matches!(
                i.rule,
                A11yAuditRule::UnnamedControl | A11yAuditRule::FocusRoleMismatch
            ) && i.key.as_deref() == Some(close_key)
        })
        .map(|i| format!("{i:?}"))
        .collect();
    assert!(
        bad.is_empty(),
        "X-200: `{close_key}` must have no UnnamedControl/FocusRoleMismatch: {bad:#?}"
    );

    let mut reached = false;
    for _ in 0..40 {
        rig.key(Key::Tab);
        if rig.focus().as_deref() == Some(close_key) {
            reached = true;
            break;
        }
    }
    assert!(
        reached,
        "X-200: Tab must reach `{close_key}`; focus = {:?}",
        rig.focus()
    );
    assert!(
        rig.has_kit_focus_ring(ring_color),
        "X-200: focused `{close_key}` must paint the kit focus ring"
    );

    let activate = if close_with_space {
        Key::Text(" ".into())
    } else {
        Key::Enter
    };
    rig.key(activate);
    assert_eq!(
        rig.rt.state.overlay, None,
        "X-200: activating `{close_key}` with keyboard must close `{overlay:?}`"
    );
}

#[test]
fn t90_x200_parity_close_button_has_name_and_focus() {
    assert_parity_close_button(Overlay::Find, "modal-close-Find in Session", false);
    assert_parity_close_button(Overlay::HistorySearch, "modal-close-Prompt History", true);
}

// ── X-201: New Session star and remove-favorite buttons ───────────────────────────────────────

#[test]
fn t90_x201_new_session_has_no_unnamed_controls() {
    let mut rig = Rig::chat();
    let ring_color = build_kit_cached_for_state(&rig.rt.state).c.border_focus;
    rig.rt.update(|s, _| {
        s.app.active_modal = Some(ActiveModal::NewSession);
        s.app.new_session_cwd = "/home/dev/other-proj".into();
        s.new_session_cwd_edit.replace_text("/home/dev/other-proj");
        s.app.folder_favorites = vec![
            "/home/dev/shop-web".into(),
            "/home/dev/rune-canvas".into(),
        ];
    });
    rig.frames(4);

    // No skips: every control in New Session must have a name and valid focus role.
    let bad: Vec<String> = rig
        .rt
        .a11y_audit()
        .into_iter()
        .filter(|i| {
            matches!(
                i.rule,
                A11yAuditRule::UnnamedControl | A11yAuditRule::FocusRoleMismatch
            )
        })
        .map(|i| format!("{i:?}"))
        .collect();
    assert!(
        bad.is_empty(),
        "X-201: NewSession has {} unnamed or role-less controls: {bad:#?}",
        bad.len()
    );

    let star = rig
        .live("new-session-star-cwd")
        .expect("NewSession shows new-session-star-cwd");
    assert_eq!(star.role, "button", "X-201: star button has role button");
    assert!(star.focusable, "X-201: star button takes focus");
    assert_eq!(
        star.accessible_name.or(star.label).as_deref(),
        Some("Star this folder"),
        "X-201: unstarred folder button is named Star this folder"
    );

    for (key, expected_name) in [
        ("fav-dir-rm-/home/dev/shop-web", "Remove shop-web from favorites"),
        (
            "fav-dir-rm-/home/dev/rune-canvas",
            "Remove rune-canvas from favorites",
        ),
    ] {
        let rm = rig
            .live(key)
            .unwrap_or_else(|| panic!("NewSession shows `{key}`"));
        assert_eq!(rm.role, "button", "X-201: `{key}` has role button");
        assert!(rm.focusable, "X-201: `{key}` takes focus");
        assert_eq!(
            rm.accessible_name.or(rm.label).as_deref(),
            Some(expected_name),
            "X-201: `{key}` has accessible name"
        );
    }

    // Tab to the star button -> focus ring -> Return stars the folder and switches label to Unstar.
    let mut reached_star = false;
    for _ in 0..30 {
        rig.key(Key::Tab);
        if rig.focus().as_deref() == Some("new-session-star-cwd") {
            reached_star = true;
            break;
        }
    }
    assert!(
        reached_star,
        "X-201: Tab must reach new-session-star-cwd; focus = {:?}",
        rig.focus()
    );
    assert!(
        rig.has_kit_focus_ring(ring_color),
        "X-201: focused new-session-star-cwd must paint kit focus ring"
    );
    rig.key(Key::Enter);
    assert!(
        rig.rt
            .state
            .app
            .folder_favorites
            .iter()
            .any(|f| f == "/home/dev/other-proj"),
        "X-201: Return on new-session-star-cwd must star the folder"
    );
    let unstar = rig
        .live("new-session-star-cwd")
        .expect("new-session-star-cwd stays mounted after starring");
    assert_eq!(
        unstar.accessible_name.or(unstar.label).as_deref(),
        Some("Unstar this folder"),
        "X-201: starred folder button is named Unstar this folder"
    );
}

// ── X-202: own-root menus (send-mode menu & default-model picker) ─────────────────────────────

#[inline(never)]
fn send_mode_menu_without_focus_closes_with(pick_item: bool) {
    let mut rig = Rig::chat();
    rig.rt.update(|s, _| {
        let room = s.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = true;
        s.app.send_mode = pp_state::SendMode::Steer;
    });
    rig.frames(4);
    rig.blur();

    // X-242 made `composer-send-mode-segment` a focusable keyboard button (so clicking it focuses
    // the opener and returns focus to it). Open the menu programmatically while blurred to exercise
    // the X-202 no-focus composer fallback, mirroring `t89_x203_more_menu_without_focus_returns_to_composer`.
    rig.rt.update(|s, _| {
        crate::ui::composer::open_mode_menu_without_focus_for_test(s);
    });
    rig.frames(4);
    assert!(
        rig.live("composer-send-mode-menu").is_some(),
        "X-202: send-mode menu must open"
    );

    if pick_item {
        // Trigger a mid-open redraw to prove the fallback survives redraws while open.
        rig.rt.update(|s, _| {
            s.app.send_mode = pp_state::SendMode::FollowUp;
        });
        rig.frames(2);
        rig.click("send-mode-interrupt");
    } else {
        rig.key(Key::Escape);
    }

    assert!(
        rig.live("composer-send-mode-menu").is_none(),
        "X-202: send-mode menu must close"
    );
    assert!(
        rig.rt.state.composer_edit.focused,
        "X-202: send-mode menu opened with nothing focused must return focus to composer; focus = {:?}",
        rig.focus()
    );
    assert_eq!(
        rig.type_letters(),
        "composer",
        "X-202: typed text after send-mode menu closes must land in composer"
    );
}

#[test]
fn t90_x202_send_mode_menu_without_focus_returns_to_composer() {
    send_mode_menu_without_focus_closes_with(false);
    send_mode_menu_without_focus_closes_with(true);
}

#[inline(never)]
fn default_model_picker_from_settings_without_workspace_focus() {
    let _reset = DefaultModelPickerReset::new();
    let mut rig = Rig::chat();
    rig.blur();

    // Open Settings with nothing focused (like a non-focusable opener / shortcut with no focus).
    rig.rt.update(|s, _| {
        s.open_settings_section(crate::app_state::SettingsSection::Models);
    });
    rig.frames(4);
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::Settings));

    // Open the inline Default Model picker from inside Settings via its Choose… button.
    for _ in 0..16 {
        let body = crate::text_flow::check::rect_of(&rig.rt, "settings-workspace-scroll");
        let target = crate::text_flow::check::rect_of(&rig.rt, "settings-default-model-picker");
        if target[1] >= body[1] && target[1] + target[3] <= body[1] + body[3] {
            break;
        }
        rig.rt.wheel(body[0] + body[2] * 0.5, body[1] + body[3] * 0.5, -160.0);
        rig.frames(2);
    }
    rig.click("settings-default-model-picker");
    assert!(
        rig.live("settings-default-model-drawer").is_some(),
        "X-202: default-model picker must open inline"
    );
    assert!(
        rig.live("settings-default-model-modal-panel").is_none(),
        "X-202: default-model picker must not open a nested modal"
    );
    rig.key(Key::Escape);
    assert!(
        rig.live("settings-default-model-drawer").is_none(),
        "X-202: Escape must close the inline default-model picker"
    );
    assert_eq!(
        rig.rt.state.app.active_modal,
        Some(ActiveModal::Settings),
        "X-202: Settings workspace must stay open under the closed picker"
    );
    assert_eq!(
        rig.focus().as_deref(),
        Some("settings-default-model-picker"),
        "X-202: closing the picker returns focus to its opener inside Settings"
    );

    // Closing Settings itself must still return focus to the composer (workspace_had_focus must
    // not have been corrupted when the inner picker closed).
    rig.key(Key::Escape);
    assert!(rig.no_dialog(), "X-202: second Escape closes Settings");
    assert!(
        rig.rt.state.composer_edit.focused,
        "X-202: closing Settings after the picker must return focus to composer; focus = {:?}",
        rig.focus()
    );
    assert_eq!(rig.type_letters(), "composer");
}

#[inline(never)]
fn default_model_picker_opened_directly_without_focus_returns_to_composer() {
    let _reset = DefaultModelPickerReset::new();
    let mut rig = Rig::chat();
    rig.blur();

    // Open the default-model picker directly via the "default-model" named action (as Launcher
    // does), with nothing focused in the workspace.
    rig.rt.update(|s, _| {
        s.run_named_action("default-model");
    });
    rig.frames(4);
    assert!(
        rig.live("settings-workspace-panel").is_some(),
        "X-202: default-model action opens the Settings workspace"
    );
    assert!(
        rig.live("settings-default-model-drawer").is_some(),
        "X-202: default-model action opens the inline picker"
    );

    // Close the workspace directly.
    rig.rt.update(|s, _| {
        s.reset_settings_workspace_after_close();
        s.app.active_modal = None;
    });
    rig.frames(6);
    assert!(rig.no_dialog());
    assert!(
        rig.rt.state.composer_edit.focused,
        "X-202: closing default-model picker without opener focus returns to composer; focus = {:?}",
        rig.focus()
    );
    assert_eq!(rig.type_letters(), "composer");
}

#[inline(never)]
fn default_model_picker_opened_directly_two_escapes_returns_to_composer() {
    let _reset = DefaultModelPickerReset::new();
    let mut rig = Rig::chat();
    rig.blur();

    rig.rt.update(|s, _| {
        s.run_named_action("default-model");
    });
    rig.frames(4);
    assert!(
        rig.live("settings-default-model-drawer").is_some(),
        "X-202: default-model action opens the inline picker"
    );

    // First Escape closes the inline picker while the Settings workspace stays open.
    rig.key(Key::Escape);
    assert!(rig.live("settings-default-model-drawer").is_none());
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::Settings));

    // Second Escape closes Settings and returns focus to the composer.
    rig.key(Key::Escape);
    assert!(rig.no_dialog());
    assert!(
        rig.rt.state.composer_edit.focused,
        "X-202: closing default-model picker then Settings returns focus to composer; focus = {:?}",
        rig.focus()
    );
    assert_eq!(rig.type_letters(), "composer");
}

#[test]
fn t90_x202_default_model_picker_without_focus_returns_to_composer() {
    default_model_picker_from_settings_without_workspace_focus();
    default_model_picker_opened_directly_without_focus_returns_to_composer();
    default_model_picker_opened_directly_two_escapes_returns_to_composer();
}

// ── X-205: Connect follows the T-74 rule ──────────────────────────────────────────────────────

#[inline(never)]
fn connect_from_composer_shortcut_closes_with(close_key: Option<&str>, label: &str) {
    let mut rig = Rig::chat();
    rig.focus_composer();

    // Open Connect via Ctrl+K (command palette) from the focused composer, replacing the launcher
    // modal with Connect in the same commit just as choosing "Server Connection" does.
    rig.shortcut(
        "k",
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::NONE
        },
    );
    assert!(rig.rt.state.app.launcher_open, "{label}: Ctrl+K opens launcher");
    rig.rt.update(|s, _| {
        s.close_launcher(false);
        s.run_named_action("connect");
    });
    rig.frames(6);
    assert_eq!(
        rig.rt.state.app.active_modal,
        Some(ActiveModal::Connect),
        "{label}: Connect opens"
    );
    assert!(
        !rig.rt.state.composer_edit.focused,
        "{label}: Connect takes focus from composer"
    );

    match close_key {
        Some(k) => rig.click(k),
        None => rig.key(Key::Escape),
    }

    assert!(rig.no_dialog(), "{label}: Connect must close");
    assert!(
        rig.rt.state.composer_edit.focused,
        "X-205 {label}: Connect opened from composer must return focus to composer, not status-connection-pill; focus = {:?}",
        rig.focus()
    );
    assert_eq!(
        rig.type_letters(),
        "composer",
        "X-205 {label}: typed text must land in composer"
    );
}

#[inline(never)]
fn connect_without_focus_in_session_returns_to_composer() {
    let mut rig = Rig::chat();
    rig.blur();

    rig.rt.update(|s, _| s.run_named_action("connect"));
    rig.frames(6);
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::Connect));

    rig.key(Key::Escape);
    assert!(rig.no_dialog(), "X-205: Connect must close");
    assert!(
        rig.rt.state.composer_edit.focused,
        "X-205: Connect opened with nothing focused in a session must return focus to composer; focus = {:?}",
        rig.focus()
    );
    assert_eq!(rig.type_letters(), "composer");
}

#[inline(never)]
fn connect_from_pill_still_returns_to_pill() {
    let mut rig = Rig::chat();
    rig.click("status-connection-pill");
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::Connect));
    rig.key(Key::Escape);
    assert!(rig.no_dialog());
    assert_eq!(
        rig.focus().as_deref(),
        Some("status-connection-pill"),
        "X-205: Connect opened from status-connection-pill still returns focus to the pill"
    );
}

#[test]
fn t90_x205_connect_from_shortcut_returns_focus_to_composer() {
    connect_from_composer_shortcut_closes_with(None, "Connect from composer via Ctrl+K, Escape");
    connect_from_composer_shortcut_closes_with(
        Some("modal-close-Connect to Pi Pocket Server"),
        "Connect from composer via Ctrl+K, Close",
    );
    connect_without_focus_in_session_returns_to_composer();
    connect_from_pill_still_returns_to_pill();
}
