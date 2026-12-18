//! T-95: Sidebar follow-ups (X-214, X-215, X-216, X-239, X-244).

use pp_state::{ActiveModal, SidebarTab};
use rune::{A11yAuditRule, Env, Key, KeyEvent, Mods, Runtime};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app_state::DesktopState;
use crate::text_flow::check::assert_no_horizontal_overflow;
use crate::ui::sidebar_memo_version;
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

    fn search_placeholder_text(&self) -> String {
        let all = self.rt.elements();
        let search_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("sidebar-search-input"))
            .expect("sidebar-search-input must render");
        let input_el = all
            .iter()
            .find(|e| {
                if e.exiting || e.key.as_deref() != Some("input") {
                    return false;
                }
                let mut cur = e.parent;
                while let Some(p) = cur {
                    if p == search_idx {
                        return true;
                    }
                    cur = all[p].parent;
                }
                false
            })
            .expect("inner input of sidebar-search-input must render");
        input_el
            .accessible_name
            .clone()
            .or_else(|| input_el.label.clone())
            .expect("search input must expose placeholder or accessible name")
    }
}

// ── X-214: Clear button fits inside search field at SIDEBAR_MIN_WIDTH (220 pt) ────────────────

#[inline(never)]
fn check_clear_button_fits_at_220(query: &str, tags: Vec<String>, label: &str) {
    let (mut st, rx) = chat_state();
    st.sidebar_pane.set_width(220.0);
    st.app.tag_filter = tags;
    st.sidebar_search_edit.replace_text(query);
    st.app.sidebar_search = query.to_string();

    let mut rig = Rig::with_state((st, rx), VIEW);
    assert_no_horizontal_overflow(&rig.rt, "sidebar-search-row", label);

    let field = rig
        .live("sidebar-search-input")
        .expect("X-214: sidebar-search-input must render");
    let clear = rig
        .live("sidebar-search-clear")
        .or_else(|| {
            let all = rig.rt.elements();
            let field_idx = all
                .iter()
                .position(|e| !e.exiting && e.key.as_deref() == Some("sidebar-search-input"))?;
            all.iter()
                .find(|e| {
                    if e.exiting || e.key.as_deref() != Some("action") {
                        return false;
                    }
                    let mut cur = e.parent;
                    while let Some(p) = cur {
                        if p == field_idx {
                            return true;
                        }
                        cur = all[p].parent;
                    }
                    false
                })
                .cloned()
        })
        .expect("X-214: clear button must render when query is non-empty");

    let field_left = field.rect[0];
    let field_right = field.rect[0] + field.rect[2];
    let field_content_right = field_right - field.inset[2];
    let clear_left = clear.rect[0];
    let clear_right = clear.rect[0] + clear.rect[2];

    assert!(
        clear_left >= field_left - 0.5 && clear_right <= field_right + 0.5,
        "X-214 ({label}): clear button [{clear_left:.1}, {clear_right:.1}] must sit inside sidebar-search-input [{field_left:.1}, {field_right:.1}]"
    );
    assert!(
        clear_right <= field_content_right + 1.0,
        "X-214 ({label}): clear button right edge ({clear_right:.1}) runs past sidebar-search-input content right ({field_content_right:.1})"
    );
    assert_eq!(clear.role, "button", "X-214 ({label}): clear button must have role button");
    assert!(clear.focusable, "X-214 ({label}): clear button must be focusable");

    // Clicking clear empties the query and hides the clear button.
    let clear_key = clear.key.expect("clear button has a key");
    rig.click(&clear_key);
    assert!(
        rig.rt.state.sidebar_search_edit.text.is_empty()
            && rig.rt.state.app.sidebar_search.is_empty(),
        "X-214 ({label}): clicking clear button must clear search text"
    );
}

#[test]
fn t95_x214_clear_button_inside_field_at_220() {
    check_clear_button_fits_at_220("migration", Vec::new(), "220pt-short-query");
    check_clear_button_fits_at_220(
        "very-long-search-query-that-exceeds-the-220pt-sidebar-field-width",
        Vec::new(),
        "220pt-long-query",
    );
    check_clear_button_fits_at_220(
        "migration",
        vec!["polish".to_string()],
        "220pt-one-tag-filter",
    );
    check_clear_button_fits_at_220(
        "migration",
        vec!["polish".to_string(), "urgent".to_string()],
        "220pt-two-tag-filters",
    );
}

// ── X-216: sidebar-new-session is a keyboard button and gets focus back ───────────────────────

#[inline(never)]
fn check_new_session_button_in_chat() {
    let mut rig = Rig::chat();
    let btn = rig
        .live("sidebar-new-session")
        .expect("X-216: sidebar-new-session must render");
    assert_eq!(btn.role, "button", "X-216: sidebar-new-session must have role button");
    assert!(btn.focusable, "X-216: sidebar-new-session must be a Tab stop");
    assert_eq!(
        btn.accessible_name.or(btn.label).as_deref(),
        Some("New session"),
        "X-216: sidebar-new-session must have accessible name 'New session'"
    );

    // No unnamed-image or focus-role-mismatch on sidebar-new-session.
    let bad_a11y: Vec<String> = rig
        .rt
        .a11y_audit()
        .into_iter()
        .filter(|i| i.key.as_deref() == Some("sidebar-new-session"))
        .filter(|i| {
            matches!(
                i.rule,
                A11yAuditRule::UnnamedControl
                    | A11yAuditRule::FocusRoleMismatch
                    | A11yAuditRule::UnnamedImage
            )
        })
        .map(|i| format!("{:?} on {:?} ({}): {}", i.rule, i.key, i.role, i.detail))
        .collect();
    assert!(
        bad_a11y.is_empty(),
        "X-216: sidebar-new-session has a11y defects:\n{}",
        bad_a11y.join("\n")
    );

    // Pointer click -> opens New Session -> Escape gives focus back to sidebar-new-session.
    rig.click("sidebar-new-session");
    assert_eq!(
        rig.rt.state.app.active_modal,
        Some(ActiveModal::NewSession),
        "X-216: click must open New Session"
    );
    assert_ne!(
        rig.focus().as_deref(),
        Some("sidebar-new-session"),
        "X-216: New Session dialog must take focus"
    );
    rig.key(Key::Escape);
    assert!(rig.no_dialog(), "X-216: Escape must close New Session");
    assert_eq!(
        rig.focus().as_deref(),
        Some("sidebar-new-session"),
        "X-216: Escape must return focus to sidebar-new-session"
    );
    assert_ne!(
        rig.type_letters(),
        "sidebar search",
        "X-216: typing after close must not land in sidebar search"
    );

    // Tab to sidebar-new-session, Return opens New Session, Close button returns focus.
    assert!(
        rig.tab_to("sidebar-new-session"),
        "X-216: Tab must reach sidebar-new-session; focus = {:?}",
        rig.focus()
    );
    rig.key(Key::Enter);
    assert_eq!(
        rig.rt.state.app.active_modal,
        Some(ActiveModal::NewSession),
        "X-216: Return on sidebar-new-session must open New Session"
    );
    rig.click("modal-close-New Session");
    assert!(rig.no_dialog(), "X-216: Close button must close New Session");
    assert_eq!(
        rig.focus().as_deref(),
        Some("sidebar-new-session"),
        "X-216: Close button must return focus to sidebar-new-session"
    );

    // Space also activates it, and Escape returns focus.
    rig.key(Key::Text(" ".into()));
    assert_eq!(
        rig.rt.state.app.active_modal,
        Some(ActiveModal::NewSession),
        "X-216: Space on sidebar-new-session must open New Session"
    );
    rig.key(Key::Escape);
    assert!(rig.no_dialog(), "X-216: Escape must close New Session after Space");
    assert_eq!(
        rig.focus().as_deref(),
        Some("sidebar-new-session"),
        "X-216: Escape after Space must return focus to sidebar-new-session"
    );
}

#[inline(never)]
fn check_new_session_button_on_home() {
    let mut rig = Rig::home();
    rig.click("sidebar-new-session");
    assert_eq!(
        rig.rt.state.app.active_modal,
        Some(ActiveModal::NewSession),
        "X-216 (Home): click must open New Session"
    );
    rig.key(Key::Escape);
    assert!(rig.no_dialog(), "X-216 (Home): Escape must close New Session");
    assert_eq!(
        rig.focus().as_deref(),
        Some("sidebar-new-session"),
        "X-216 (Home): Escape must return focus to sidebar-new-session"
    );
}

#[test]
fn t95_x216_new_session_button_gets_focus_back() {
    check_new_session_button_in_chat();
    check_new_session_button_on_home();
}

// ── X-239: Sidebar width drag rebuilds sidebar memo (8 pt steps) ──────────────────────────────

#[test]
fn t95_x239_sidebar_width_drag_rebuilds_memo() {
    let (mut st, rx) = chat_state();
    st.sidebar_pane.set_width(300.0);
    st.app.tag_filter.clear();
    st.sidebar_search_edit.clear();
    st.app.sidebar_search.clear();

    let mut rig = Rig::with_state((st, rx), VIEW);
    let ver_300 = sidebar_memo_version(&rig.rt.state);
    assert_eq!(
        rig.search_placeholder_text(),
        "Search titles or folders",
        "X-239: at 300 pt sidebar, full placeholder renders"
    );

    // Dragging the sidebar narrower without touching any other sidebar state must change
    // sidebar_memo_version and immediately rebuild the sidebar so the shorter placeholder fits.
    rig.rt.update(|s, _| {
        s.sidebar_pane.set_width(220.0);
    });
    let ver_220 = sidebar_memo_version(&rig.rt.state);
    assert_ne!(
        ver_220, ver_300,
        "X-239: changing sidebar width from 300 pt to 220 pt must change sidebar_memo_version"
    );
    rig.frames(4);

    assert_eq!(
        rig.search_placeholder_text(),
        "Search",
        "X-239: narrowing sidebar to 220 pt must rebuild sidebar memo and shorten placeholder"
    );
    assert_no_horizontal_overflow(&rig.rt, "sidebar-search-row", "x239-narrowed-220");

    // 8 pt step granularity: moving by 8 pt crosses a bucket; a 1 pt nudge inside an 8 pt
    // bucket keeps the same memo version.
    rig.rt.update(|s, _| {
        s.sidebar_pane.set_width(224.0);
    });
    let ver_224 = sidebar_memo_version(&rig.rt.state);
    rig.rt.update(|s, _| {
        s.sidebar_pane.set_width(225.0);
    });
    let ver_225 = sidebar_memo_version(&rig.rt.state);
    assert_eq!(
        ver_224, ver_225,
        "X-239: widths in the same 8 pt bucket (224 and 225) must share a memo version"
    );
    rig.rt.update(|s, _| {
        s.sidebar_pane.set_width(232.0);
    });
    let ver_232 = sidebar_memo_version(&rig.rt.state);
    assert_ne!(
        ver_224, ver_232,
        "X-239: widths 8 pt apart (224 and 232) must produce distinct memo versions"
    );

    // Widening back to 300 pt rebuilds the sidebar memo with the full placeholder again.
    rig.rt.update(|s, _| {
        s.sidebar_pane.set_width(300.0);
    });
    rig.frames(4);
    assert_eq!(
        rig.search_placeholder_text(),
        "Search titles or folders",
        "X-239: widening sidebar back to 300 pt must restore the full placeholder"
    );
}

// ── X-244: Pinned row pin icon is a11y_hidden and row name mentions pinned ────────────────────

#[inline(never)]
fn check_pinned_row_a11y(tab: SidebarTab, expected_pin_prefix: &str, label: &str) {
    let (mut st, rx) = chat_state();
    st.app.sidebar_tab = tab;
    st.quiet_expanded = true;
    let newest = st
        .app
        .sessions
        .iter()
        .map(|s| s.updated_at)
        .max()
        .unwrap_or(1_700_000_000_000);
    let pinned_id = st
        .app
        .sessions
        .iter()
        .find(|s| !s.is_archived())
        .expect("demo has an active session")
        .id;
    let unpinned_id = st
        .app
        .sessions
        .iter()
        .find(|s| !s.is_archived() && s.id != pinned_id)
        .expect("demo has a second active session")
        .id;
    if let Some(sess) = st.app.sessions.iter_mut().find(|s| s.id == pinned_id) {
        sess.updated_at = newest;
    }
    if let Some(sess) = st.app.sessions.iter_mut().find(|s| s.id == unpinned_id) {
        sess.updated_at = newest.saturating_sub(1_000);
    }
    let pinned_title = st
        .app
        .sessions
        .iter()
        .find(|s| s.id == pinned_id)
        .unwrap()
        .display_title()
        .to_string();
    st.app.pinned_sessions.clear();
    st.app.pinned_sessions.insert(pinned_id);

    let rig = Rig::with_state((st, rx), VIEW);

    let pin_el = rig
        .rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with(expected_pin_prefix) && k.ends_with(&format!("-{pinned_id}")))
        })
        .unwrap_or_else(|| {
            panic!("X-244 ({label}): expected pin icon with prefix `{expected_pin_prefix}` for session {pinned_id}")
        });
    let pin_key = pin_el.key.clone().unwrap();

    // No unnamed-image finding for any sess-pin-* icon.
    let unnamed_pins: Vec<String> = rig
        .rt
        .a11y_audit()
        .into_iter()
        .filter(|i| {
            i.rule == A11yAuditRule::UnnamedImage
                && i.key.as_deref().is_some_and(|k| k.starts_with("sess-pin-"))
        })
        .map(|i| format!("{:?} on {:?} ({}): {}", i.rule, i.key, i.role, i.detail))
        .collect();
    assert!(
        unnamed_pins.is_empty(),
        "X-244 ({label}): pin icon `{pin_key}` must not trigger unnamed-image:\n{}",
        unnamed_pins.join("\n")
    );

    // Pinned row's accessible name includes both title and "pinned".
    let pinned_row = rig
        .rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("sess-main-") && k.ends_with(&format!("-{pinned_id}")))
        })
        .unwrap_or_else(|| panic!("X-244 ({label}): pinned row sess-main-*-{pinned_id} must render"));
    let pinned_name = pinned_row
        .accessible_name
        .or(pinned_row.label)
        .unwrap_or_default();
    assert!(
        pinned_name.contains(&pinned_title) && pinned_name.to_ascii_lowercase().contains("pinned"),
        "X-244 ({label}): pinned row name must contain title {pinned_title:?} and 'pinned', got {pinned_name:?}"
    );

    // Unpinned row's accessible name must not claim "pinned".
    if let Some(unpinned_row) = rig.rt.elements().into_iter().find(|e| {
        !e.exiting
            && e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("sess-main-") && k.ends_with(&format!("-{unpinned_id}")))
    }) {
        let unpinned_name = unpinned_row
            .accessible_name
            .or(unpinned_row.label)
            .unwrap_or_default();
        assert!(
            !unpinned_name.to_ascii_lowercase().contains("pinned"),
            "X-244 ({label}): unpinned row name must not say 'pinned', got {unpinned_name:?}"
        );
    }
}

#[test]
fn t95_x244_pinned_row_has_no_unnamed_image() {
    check_pinned_row_a11y(SidebarTab::Recent, "sess-pin-recent-", "Recent");
    check_pinned_row_a11y(SidebarTab::Priority, "sess-pin-", "Priority");
}
