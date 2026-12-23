//! T-89: Openers are keyboard buttons (X-199) and the top-bar More menu has the T-74
//! composer fallback when opened without focus (X-203).

use pp_state::{ActiveModal, RailDestination};
use rune::{A11yAuditRule, Env, Key, KeyEvent, Mods, Runtime};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app_state::{DesktopState, Overlay};
use crate::ui::topbar::TopbarMoreMenu;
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

struct Rig {
    rt: Runtime<DesktopState>,
    clock: f64,
    _rx: UnboundedReceiver<BackendCommand>,
}

impl Rig {
    #[inline(never)]
    fn chat() -> Self {
        Self::with_state(chat_state(), VIEW)
    }

    #[inline(never)]
    fn home() -> Self {
        let (mut st, rx) = chat_state();
        st.app.active_session = None;
        Self::with_state((st, rx), VIEW)
    }

    #[inline(never)]
    fn chat_tools() -> Self {
        let (mut st, rx) = chat_state();
        st.app.rail_dest = RailDestination::Tools;
        Self::with_state((st, rx), VIEW)
    }

    #[inline(never)]
    fn home_tools() -> Self {
        let (mut st, rx) = chat_state();
        st.app.active_session = None;
        st.app.rail_dest = RailDestination::Tools;
        Self::with_state((st, rx), VIEW)
    }

    #[inline(never)]
    fn chat_narrow_for_more() -> Self {
        let (mut st, rx) = chat_state();
        crate::ui::topbar::turn_on_every_button(&mut st);
        Self::with_state((st, rx), (760.0, 800.0))
    }

    #[inline(never)]
    fn with_state(
        (st, rx): (DesktopState, UnboundedReceiver<BackendCommand>),
        view: (f32, f32),
    ) -> Self {
        let rt = Runtime::new(st, crate::ui::render_root, view, Env::new(true, 1.0));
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

    fn tab_to(&mut self, target: &str) -> bool {
        for _ in 0..250 {
            self.key(Key::Tab);
            if self.focus().as_deref() == Some(target) {
                return true;
            }
        }
        false
    }

    fn no_dialog(&self) -> bool {
        self.rt.state.app.active_modal.is_none()
            && self.rt.state.overlay.is_none()
            && !self.rt.state.app.launcher_open
            && self.rt.state.topbar_more_menu.is_none()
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

// ── X-199: Top-bar icon buttons ───────────────────────────────────────────────────────────────

#[test]
fn t89_x199_topbar_find_is_tab_stop_and_gets_focus_back() {
    let mut rig = Rig::chat();
    let find = rig.key_with_prefix("topbar-find-");
    let el = rig.live(&find).expect("topbar-find-* must render");
    assert_eq!(el.role, "button", "X-199: `{find}` must have role button");
    assert!(el.focusable, "X-199: `{find}` must be a Tab stop");
    assert_eq!(
        el.accessible_name.or(el.label).as_deref(),
        Some("Find in session"),
        "X-199: `{find}` must keep its accessible name"
    );

    // Tab to topbar-find-*, press Return -> opens Find, Escape -> focus back on topbar-find-*.
    assert!(
        rig.tab_to(&find),
        "X-199: Tab must reach `{find}`; focus = {:?}",
        rig.focus()
    );
    rig.key(Key::Enter);
    assert_eq!(
        rig.rt.state.overlay,
        Some(Overlay::Find),
        "X-199: Return on `{find}` must open Find"
    );
    rig.key(Key::Escape);
    assert!(rig.no_dialog(), "X-199: Escape must close Find");
    assert_eq!(
        rig.focus().as_deref(),
        Some(find.as_str()),
        "X-199: Escape must give focus back to `{find}`"
    );

    // Space also activates it, and Escape gives focus back.
    rig.key(Key::Text(" ".into()));
    assert_eq!(
        rig.rt.state.overlay,
        Some(Overlay::Find),
        "X-199: Space on `{find}` must open Find"
    );
    rig.key(Key::Escape);
    assert_eq!(
        rig.focus().as_deref(),
        Some(find.as_str()),
        "X-199: Escape after Space must give focus back to `{find}`"
    );

    // Pointer click from nothing focused also gives focus back to topbar-find-*, not composer.
    rig.rt.update(|_, tx| tx.blur());
    rig.frames(2);
    rig.click(&find);
    assert_eq!(rig.rt.state.overlay, Some(Overlay::Find));
    rig.key(Key::Escape);
    assert_eq!(
        rig.focus().as_deref(),
        Some(find.as_str()),
        "X-199: Escape after clicking `{find}` must give focus back to it"
    );
}

// ── X-199: Model chip ─────────────────────────────────────────────────────────────────────────

#[test]
fn t89_x199_model_chip_gets_focus_back() {
    let mut rig = Rig::chat();
    let chip = rig
        .live("composer-model-chip")
        .expect("composer-model-chip must render");
    assert_eq!(chip.role, "button", "X-199: model chip must have role button");
    assert!(chip.focusable, "X-199: model chip must be a Tab stop");
    let name = chip.accessible_name.or(chip.label).unwrap_or_default();
    assert!(
        name.starts_with("claude-sonnet-4-6") && name.contains("Model"),
        "X-199/X-231: model chip accessible name must start with visible model and name Model, got {name:?}"
    );

    // Tab to model chip, Return -> ModelPicker, Escape -> focus back on model chip.
    assert!(
        rig.tab_to("composer-model-chip"),
        "X-199: Tab must reach `composer-model-chip`; focus = {:?}",
        rig.focus()
    );
    rig.key(Key::Enter);
    assert_eq!(
        rig.rt.state.app.active_modal,
        Some(ActiveModal::ModelPicker),
        "X-199: Return on model chip must open ModelPicker"
    );
    rig.key(Key::Escape);
    assert!(rig.no_dialog(), "X-199: Escape must close ModelPicker");
    assert_eq!(
        rig.focus().as_deref(),
        Some("composer-model-chip"),
        "X-199: Escape must give focus back to `composer-model-chip`"
    );

    // Space also activates it, and Escape gives focus back.
    rig.key(Key::Text(" ".into()));
    assert_eq!(
        rig.rt.state.app.active_modal,
        Some(ActiveModal::ModelPicker),
        "X-199: Space on model chip must open ModelPicker"
    );
    rig.key(Key::Escape);
    assert_eq!(
        rig.focus().as_deref(),
        Some("composer-model-chip"),
        "X-199: Escape after Space must give focus back to `composer-model-chip`"
    );

    // Pointer click from nothing focused gives focus back to model chip, not composer.
    rig.rt.update(|_, tx| tx.blur());
    rig.frames(2);
    rig.click("composer-model-chip");
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::ModelPicker));
    rig.key(Key::Escape);
    assert_eq!(
        rig.focus().as_deref(),
        Some("composer-model-chip"),
        "X-199: Escape after clicking model chip must give focus back to it"
    );
}

// ── X-199: Tools rows ─────────────────────────────────────────────────────────────────────────

#[test]
fn t89_x199_tools_providers_row_gets_focus_back() {
    let mut rig = Rig::chat_tools();
    let row_el = rig
        .live("tool-providers")
        .expect("tool-providers must render on Tools page");
    assert_eq!(row_el.role, "button", "X-199: tool-providers must have role button");
    assert!(row_el.focusable, "X-199: tool-providers must be a Tab stop");
    assert_eq!(
        row_el.accessible_name.or(row_el.label).as_deref(),
        Some("Providers & Models"),
        "X-199: tool-providers must be named Providers & Models"
    );

    // Tab to tool-providers, Return -> Providers sheet, Escape -> focus back on tool-providers.
    assert!(
        rig.tab_to("tool-providers"),
        "X-199: Tab must reach `tool-providers`; focus = {:?}",
        rig.focus()
    );
    rig.key(Key::Enter);
    assert_eq!(
        rig.rt.state.app.active_modal,
        Some(ActiveModal::Providers),
        "X-199: Return on tool-providers must open Providers"
    );
    rig.key(Key::Escape);
    assert!(rig.no_dialog(), "X-199: Escape must close Providers");
    assert_eq!(
        rig.focus().as_deref(),
        Some("tool-providers"),
        "X-199: Escape must give focus back to `tool-providers`"
    );

    // Space also activates it, and Escape gives focus back.
    rig.key(Key::Text(" ".into()));
    assert_eq!(
        rig.rt.state.app.active_modal,
        Some(ActiveModal::Providers),
        "X-199: Space on tool-providers must open Providers"
    );
    rig.key(Key::Escape);
    assert_eq!(
        rig.focus().as_deref(),
        Some("tool-providers"),
        "X-199: Escape after Space must give focus back to `tool-providers`"
    );

    // Pointer click from nothing focused gives focus back to tool-providers, not composer.
    rig.rt.update(|_, tx| tx.blur());
    rig.frames(2);
    rig.click("tool-providers");
    assert_eq!(rig.rt.state.app.active_modal, Some(ActiveModal::Providers));
    rig.key(Key::Escape);
    assert_eq!(
        rig.focus().as_deref(),
        Some("tool-providers"),
        "X-199: Escape after clicking tool-providers must give focus back to it"
    );
}

// ── X-203: Top-bar More menu composer fallback & opener return ───────────────────────────────

#[inline(never)]
fn assert_more_menu_without_focus_returns_to_composer() {
    let mut rig = Rig::chat_narrow_for_more();
    let more_btn = rig.key_with_prefix("topbar-more-");
    let room_id = rig.rt.state.app.active_session.expect("active session");

    rig.rt.update(|_, tx| tx.blur());
    rig.frames(2);
    assert_eq!(rig.focus(), None, "nothing has focus before opening More menu");

    // Open the More menu programmatically while nothing has focus.
    let anchor = more_btn.clone();
    rig.rt.update(move |s, _| {
        s.topbar_more_menu = Some(TopbarMoreMenu {
            room_id,
            anchor_key: anchor.clone(),
        });
    });
    rig.frames(6);
    let menu_key = format!("topbar-more-menu-{room_id}");
    assert!(
        rig.live(&menu_key).is_some(),
        "X-203: More menu `{menu_key}` must open"
    );

    rig.key(Key::Escape);
    assert!(rig.no_dialog(), "X-203: Escape must close the More menu");
    assert!(
        rig.rt.state.composer_edit.focused,
        "X-203: More menu opened without focus must return focus to the composer; focus = {:?}",
        rig.focus()
    );
    assert_eq!(
        rig.type_letters(),
        "composer",
        "X-203: typing after closing More menu must go into the composer"
    );
}

#[inline(never)]
fn assert_more_menu_from_opener_returns_to_opener() {
    let mut rig = Rig::chat_narrow_for_more();
    let more_btn = rig.key_with_prefix("topbar-more-");
    let room_id = rig.rt.state.app.active_session.expect("active session");
    let menu_key = format!("topbar-more-menu-{room_id}");

    // Clicking the keyboard-focusable More button returns focus to it on Escape.
    rig.click(&more_btn);
    assert!(rig.live(&menu_key).is_some(), "clicking `{more_btn}` opens More menu");
    rig.key(Key::Escape);
    assert!(rig.no_dialog(), "Escape closes More menu");
    assert_eq!(
        rig.focus().as_deref(),
        Some(more_btn.as_str()),
        "X-203/X-199: Escape must return focus to the More button opener `{more_btn}`"
    );

    // Opening via keyboard Return also returns focus to the More button on Escape.
    rig.key(Key::Enter);
    assert!(rig.live(&menu_key).is_some(), "Return on `{more_btn}` opens More menu");
    rig.key(Key::Escape);
    assert!(rig.no_dialog());
    assert_eq!(
        rig.focus().as_deref(),
        Some(more_btn.as_str()),
        "X-203/X-199: Escape after Return must return focus to `{more_btn}`"
    );
}

#[test]
fn t89_x203_more_menu_without_focus_returns_to_composer() {
    assert_more_menu_without_focus_returns_to_composer();
    assert_more_menu_from_opener_returns_to_opener();
}

// ── A11y counts on Home and Session at 1280x800 ──────────────────────────────────────────────

struct A11yCounts {
    unnamed: usize,
    focus_role_mismatch: usize,
    label_in_name: usize,
    unfocusable_buttons: usize,
    unfocusable_tool_rows: usize,
    total_audit: usize,
}

#[inline(never)]
fn audit_scene(rig: &Rig, label: &str) -> A11yCounts {
    let issues = rig.rt.a11y_audit();
    let unnamed = issues
        .iter()
        .filter(|i| i.rule == A11yAuditRule::UnnamedControl)
        .count();
    let focus_role_mismatch = issues
        .iter()
        .filter(|i| i.rule == A11yAuditRule::FocusRoleMismatch)
        .count();
    let label_in_name = issues
        .iter()
        .filter(|i| i.rule == A11yAuditRule::LabelInNameMismatch)
        .count();
    let elements = rig.rt.elements();
    let unfocusable_buttons = elements
        .iter()
        .filter(|e| !e.exiting && e.role == "button" && !e.focusable)
        .count();
    let unnamed_buttons = elements
        .iter()
        .filter(|e| {
            !e.exiting
                && e.role == "button"
                && e.accessible_name
                    .as_deref()
                    .or(e.label.as_deref())
                    .is_none_or(|s| s.trim().is_empty())
        })
        .count();
    let unfocusable_tool_rows = elements
        .iter()
        .filter(|e| {
            !e.exiting
                && e.key.as_deref().is_some_and(|k| k.starts_with("tool-"))
                && !e.focusable
        })
        .count();
    eprintln!(
        "T89-A11Y [{label}]: total_audit={} audit_unnamed={} audit_focus_role={} audit_label_in_name={} unnamed_buttons={} unfocusable_buttons={} unfocusable_tool_rows={}",
        issues.len(),
        unnamed,
        focus_role_mismatch,
        label_in_name,
        unnamed_buttons,
        unfocusable_buttons,
        unfocusable_tool_rows,
    );
    A11yCounts {
        unnamed,
        focus_role_mismatch,
        label_in_name,
        unfocusable_buttons,
        unfocusable_tool_rows,
        total_audit: issues.len(),
    }
}

#[inline(never)]
fn assert_no_owned_audit_issues(rig: &Rig, label: &str) {
    let owned_key = |k: &str| {
        k == "composer-model-chip"
            || k.starts_with("tool-")
            || k.starts_with("topbar-find-")
            || k.starts_with("topbar-files-")
            || k.starts_with("topbar-peeks-")
            || k.starts_with("topbar-tags-")
            || k.starts_with("topbar-people-")
            || k.starts_with("topbar-browser-")
            || k.starts_with("topbar-design-")
            || k.starts_with("topbar-more-")
    };
    let bad: Vec<String> = rig
        .rt
        .a11y_audit()
        .into_iter()
        .filter(|i| i.key.as_deref().is_some_and(owned_key))
        .filter(|i| {
            matches!(
                i.rule,
                A11yAuditRule::UnnamedControl
                    | A11yAuditRule::FocusRoleMismatch
                    | A11yAuditRule::LabelInNameMismatch
            )
        })
        .map(|i| format!("{i:?}"))
        .collect();
    assert!(
        bad.is_empty(),
        "T-89 [{label}]: owned openers must have 0 a11y audit issues, got: {bad:#?}"
    );
}

#[inline(never)]
fn check_home_a11y() -> A11yCounts {
    let rig = Rig::home();
    let counts = audit_scene(&rig, "home-1280x800");
    assert_no_owned_audit_issues(&rig, "home-1280x800");
    counts
}

#[inline(never)]
fn check_home_tools_a11y() -> A11yCounts {
    let rig = Rig::home_tools();
    let counts = audit_scene(&rig, "home-tools-1280x800");
    assert_no_owned_audit_issues(&rig, "home-tools-1280x800");
    counts
}

#[inline(never)]
fn check_session_a11y() -> A11yCounts {
    let rig = Rig::chat();
    let counts = audit_scene(&rig, "session-1280x800");
    assert_no_owned_audit_issues(&rig, "session-1280x800");
    counts
}

#[inline(never)]
fn check_session_tools_a11y() -> A11yCounts {
    let rig = Rig::chat_tools();
    let counts = audit_scene(&rig, "session-tools-1280x800");
    assert_no_owned_audit_issues(&rig, "session-tools-1280x800");
    counts
}

#[test]
fn t89_a11y_openers_clean_on_home_and_session() {
    let home = check_home_a11y();
    let home_tools = check_home_tools_a11y();
    let session = check_session_a11y();
    let session_tools = check_session_tools_a11y();

    assert_eq!(
        home_tools.unfocusable_tool_rows, 0,
        "X-199: every Tools row on Home must be focusable"
    );
    assert_eq!(
        session_tools.unfocusable_tool_rows, 0,
        "X-199: every Tools row on Session must be focusable"
    );
    // Keep counts read so the audit helper stays wired without dead_code warnings.
    assert!(
        home.unnamed
            + home.focus_role_mismatch
            + home.label_in_name
            + home.unfocusable_buttons
            + home.total_audit
            + session.unfocusable_buttons
            < usize::MAX
    );
}
