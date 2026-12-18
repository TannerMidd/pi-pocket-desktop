use std::cell::Cell;
use std::rc::Rc;

use pp_state::SendMode;
use rune::{Align, Color, Cursor, El, HasPopup, Side, Tx, col, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_toggle};

/// Send modes offered while Pi works, matching `pi-pocket/web/composer-bars.js:35-39` (`SEND_MODES`).
pub(crate) const SEND_MODES: &[(SendMode, &str, &str)] = &[
    (SendMode::Steer, "Steer", "Send between steps"),
    (SendMode::FollowUp, "Queue", "Send after this run"),
    (
        SendMode::Interrupt,
        "Interrupt",
        "Stop run now and send; queued messages stay",
    ),
];

thread_local! {
    /// Whether the composer send-mode menu is open (`ModePick` in `web/composer-bars.js`).
    static MODE_MENU_OPEN: Cell<bool> = const { Cell::new(false) };
    /// X-202: whether closing the send-mode menu should fall back to focusing the composer
    /// (captured when opened while nothing in the workspace had focus).
    static MODE_MENU_FALLBACK: Cell<bool> = const { Cell::new(false) };
    static MODE_MENU_GEN: Rc<Cell<u64>> = Rc::new(Cell::new(0));
}

fn is_mode_menu_open() -> bool {
    MODE_MENU_GEN.with(rune::memo::track_generation);
    MODE_MENU_OPEN.get()
}

fn set_mode_menu_open(open: bool) {
    if !open {
        MODE_MENU_FALLBACK.set(false);
    }
    if MODE_MENU_OPEN.replace(open) != open {
        MODE_MENU_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    }
}

fn toggle_mode_menu(s: &DesktopState) -> bool {
    let next = !MODE_MENU_OPEN.get();
    if next {
        MODE_MENU_FALLBACK.set(!s.workspace_had_focus && s.app.active_session.is_some());
    }
    set_mode_menu_open(next);
    next
}

#[cfg(test)]
pub(crate) fn open_mode_menu_without_focus_for_test(s: &DesktopState) {
    set_mode_menu_open(false);
    toggle_mode_menu(s);
}

fn mode_meta(mode: SendMode) -> (&'static str, &'static str) {
    SEND_MODES
        .iter()
        .find_map(|&(m, label, help)| (m == mode).then_some((label, help)))
        .unwrap_or(("Steer", "Send between steps"))
}

/// Renders Steer, Queue, and Interrupt as one compact button and anchored menu (`ModePick` in
/// `web/composer-bars.js:1-60`), keeping the composer toolbar within its narrow-width budget.
pub(super) fn render_send_mode_segment(active: SendMode, k: &Kit, t: &PocketTokens) -> El {
    let (active_label, active_help) = mode_meta(active);
    let open = is_mode_menu_open();
    let is_interrupt = active == SendMode::Interrupt;

    let (trigger_fill, trigger_hover, trigger_border, label_fg, caret_fg) = if is_interrupt {
        (
            t.warn_soft,
            t.warn.alpha(0.24),
            t.warn.alpha(0.45),
            t.warn,
            t.warn,
        )
    } else {
        let fg = match active {
            SendMode::Steer => t.brand,
            SendMode::FollowUp => t.text,
            SendMode::Interrupt => t.warn,
        };
        (
            if open { t.card_raised } else { t.well },
            t.card_raised,
            if open { t.hair_strong } else { t.hair },
            fg,
            t.muted,
        )
    };

    let trigger_body = row()
        .key("composer-send-mode-segment")
        .help(active_help)
        .items_center()
        .h(28.0)
        .gap(4.0)
        .px(9.0)
        .radius(t.r_pill)
        .fill(trigger_fill)
        .hover_fill(trigger_hover)
        .border(1.0, trigger_border)
        .child(
            text(active_label)
                .font(k.ty.small_medium)
                .color(label_fg),
        )
        .child(icons::svg(&icons::CHEVRON_DOWN, 11.0, caret_fg).a11y_hidden());
    let trigger = headless::Button::new(kit_focus_ring(
        trigger_body.cursor(Cursor::Pointer).hit(),
        k,
    ))
    .label(format!("{active_label} — Send as"))
    .press_on_return(true)
    .on_press(|s: &mut DesktopState, tx: &mut Tx| {
        if toggle_mode_menu(s) {
            tx.instant();
        }
    })
    .expanded(open)
    .has_popup(HasPopup::Menu)
    .build();

    let mut wrap = row()
        .key("composer-send-mode-wrap")
        .items_center()
        .child(trigger);

    if open {
        let mut menu = col()
            .key("composer-send-mode-menu")
            .anchored("composer-send-mode-segment", Side::Top, Align::End, 6.0)
            .raise()
            .modal(true, |_: &mut DesktopState| set_mode_menu_open(false))
            .role("menu")
            .label("Send as")
            .w(232.0)
            .padding(5.0)
            .gap(2.0)
            .radius(t.r_card)
            .fill(t.panel)
            .border(1.0, t.hair_strong)
            .shadow(
                8.0,
                24.0,
                Color::BLACK.alpha(if t.is_light { 0.14 } else { 0.44 }),
            );
        // X-202: match the T-74 overlay rule on the send-mode menu's own modal root.
        if MODE_MENU_FALLBACK.get() {
            menu = menu.focus_return(crate::ui::COMPOSER_FOCUS);
        }

        for &(mode, short_label, tip) in SEND_MODES {
            let is_active = mode == active;
            let active_fg = match mode {
                SendMode::Steer => t.brand,
                SendMode::FollowUp => t.text,
                SendMode::Interrupt => t.warn,
            };
            let item_fill = if is_active {
                if mode == SendMode::Interrupt {
                    t.warn_soft
                } else {
                    t.brand_soft
                }
            } else {
                Color::TRANSPARENT
            };
            let item_hover = if is_active {
                item_fill
            } else {
                t.card_raised
            };
            let name_fg = if is_active || mode == SendMode::Interrupt {
                active_fg
            } else {
                t.text
            };

            let mut item_body = row()
                .key(format!("send-mode-{}", mode.as_api_str()))
                .help(tip)
                .w_full()
                .items_center()
                .gap(8.0)
                .px(9.0)
                .py(6.0)
                .radius(t.r_row)
                .fill(item_fill)
                .hover_fill(item_hover)
                .child(
                    col()
                        .fluid()
                        .grow(1.0)
                        .gap(1.0)
                        .child(
                            text(short_label)
                                .font(k.ty.small_medium)
                                .color(name_fg)
                                .flow(),
                        )
                        .child(
                            text(tip)
                                .font(k.ty.text_xsmall)
                                .color(t.muted)
                                .flow()
                                .a11y_hidden(),
                        ),
                );

            if is_active {
                item_body = item_body.child(icons::svg(&icons::CHECK, 13.0, active_fg).a11y_hidden());
            }

            let item = sheet_toggle(
                item_body,
                short_label,
                Some(tip),
                is_active,
                k,
                move |s: &mut DesktopState| {
                    s.app.send_mode = mode;
                    set_mode_menu_open(false);
                },
            );

            menu = menu.child(item);
        }

        wrap = wrap.child(menu);
    }

    wrap
}

#[cfg(test)]
mod tests {
    use pp_state::SendMode;
    use rune::{Cx, El, Env, Runtime, col};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::composer::render_composer;

    use super::set_mode_menu_open;

    struct MenuResetGuard;
    impl MenuResetGuard {
        fn new() -> Self {
            set_mode_menu_open(false);
            Self
        }
    }
    impl Drop for MenuResetGuard {
        fn drop(&mut self) {
            set_mode_menu_open(false);
        }
    }

    fn composer_view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let room = s.app.active_room().expect("active room");
        col()
            .key("test-mode-root")
            .w_full()
            .child(render_composer(s, room, &k))
    }

    fn busy_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = true;
        st.app.send_mode = SendMode::Steer;
        st
    }

    #[test]
    fn b107d_p123_busy_mode_control_offers_three_options_and_selects_interrupt() {
        let _guard = MenuResetGuard::new();
        let mut rt = Runtime::new(busy_state(), composer_view, (480.0, 420.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        // Open the mode menu from the compact trigger.
        rt.click("composer-send-mode-segment");
        rt.frame(2.5);

        for (key, expected_help) in [
            ("send-mode-steer", "Send between steps"),
            ("send-mode-followUp", "Send after this run"),
            (
                "send-mode-interrupt",
                "Stop run now and send; queued messages stay",
            ),
        ] {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("expected mode option {key} to be offered while busy"));
            assert_eq!(
                el.help.as_deref(),
                Some(expected_help),
                "mode option {key} help text must match web"
            );
        }

        assert_no_horizontal_overflow(&rt, "composer-toolbar", "busy mode menu open at 480");

        // Selecting Interrupt updates send_mode and closes the menu.
        rt.click("send-mode-interrupt");
        rt.frame(3.0);
        assert_eq!(rt.state.app.send_mode, SendMode::Interrupt);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("composer-send-mode-menu")),
            "picking a mode must close the menu"
        );
        assert_no_horizontal_overflow(&rt, "composer-toolbar", "Interrupt selected at 480");
    }

    #[test]
    fn b107d_p123_interrupt_selected_fits_narrow_toolbar() {
        let _guard = MenuResetGuard::new();
        for col_w in [360.0, 408.0, 480.0, 640.0] {
            let mut st = busy_state();
            st.app.send_mode = SendMode::Interrupt;
            let mut rt = Runtime::new(st, composer_view, (col_w, 420.0), Env::new(true, 1.0));
            for step in 0..4 {
                rt.frame(step as f64 * 0.5);
            }
            assert_no_horizontal_overflow(
                &rt,
                "composer-toolbar",
                &format!("Interrupt selected at col_w={col_w}"),
            );
        }
    }

    fn t105_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn t105_has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: rune::Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && t105_color_close(*color, ring_color)
            )
        })
    }

    #[inline(never)]
    fn t105_audit_composer_scene(label: &str, open_menu: bool) {
        let _guard = MenuResetGuard::new();
        let mut rt = Runtime::new(
            busy_state(),
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        if open_menu {
            rt.click("composer-send-mode-segment");
            for step in 4..8 {
                rt.frame(step as f64 * 0.25);
            }
        }
        let issues = rt.a11y_audit();
        let unnamed = issues
            .iter()
            .filter(|i| i.rule == rune::A11yAuditRule::UnnamedControl)
            .count();
        let focus_role = issues
            .iter()
            .filter(|i| i.rule == rune::A11yAuditRule::FocusRoleMismatch)
            .count();
        let label_in_name = issues
            .iter()
            .filter(|i| i.rule == rune::A11yAuditRule::LabelInNameMismatch)
            .count();
        let small_target = issues
            .iter()
            .filter(|i| i.rule == rune::A11yAuditRule::SmallTarget)
            .count();
        eprintln!(
            "T105-A11Y [{label}]: total_audit={} unnamed={} focus_role={} label_in_name={} small_target={}",
            issues.len(),
            unnamed,
            focus_role,
            label_in_name,
            small_target,
        );
        for i in &issues {
            if matches!(
                i.rule,
                rune::A11yAuditRule::UnnamedControl
                    | rune::A11yAuditRule::FocusRoleMismatch
                    | rune::A11yAuditRule::LabelInNameMismatch
            ) {
                eprintln!("  T105-A11Y-ISSUE [{label}]: {i:?}");
            }
        }
    }

    #[test]
    fn t105_a11y_composer_audit() {
        t105_audit_composer_scene("composer-busy-closed", false);
        t105_audit_composer_scene("composer-busy-menu-open", true);
    }

    #[test]
    fn t105_x242_send_mode_tab_stop() {
        let _guard = MenuResetGuard::new();
        let st = busy_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }

        let trigger = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("composer-send-mode-segment"))
            .expect("X-242: composer-send-mode-segment must render while busy");
        assert_eq!(
            trigger.role, "button",
            "X-242: composer-send-mode-segment must have role button"
        );
        assert!(
            trigger.focusable,
            "X-242: composer-send-mode-segment must be a Tab stop"
        );
        let trigger_name = trigger
            .accessible_name
            .or(trigger.label)
            .unwrap_or_default();
        assert!(
            !trigger_name.trim().is_empty() && trigger_name.starts_with("Steer"),
            "X-242: composer-send-mode-segment name must start with visible label 'Steer', got {trigger_name:?}"
        );

        let trigger_bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("composer-send-mode-segment"))
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::LabelInNameMismatch
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            trigger_bad.is_empty(),
            "X-242: composer-send-mode-segment must have zero a11y audit issues: {trigger_bad:#?}"
        );

        let mut reached_trigger = false;
        for _ in 0..200 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("composer-send-mode-segment") {
                reached_trigger = true;
                break;
            }
        }
        assert!(
            reached_trigger,
            "X-242: Tab must reach composer-send-mode-segment; focus = {:?}",
            rt.presented_focus_key()
        );
        clock += 0.25;
        assert!(
            t105_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-242: focused composer-send-mode-segment must paint the kit focus ring"
        );

        // Return on the focused trigger opens the send-mode menu.
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::NONE,
        });
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("composer-send-mode-menu")),
            "X-242: Return on composer-send-mode-segment must open the send-mode menu"
        );

        for (item_key, visible) in [
            ("send-mode-steer", "Steer"),
            ("send-mode-followUp", "Queue"),
            ("send-mode-interrupt", "Interrupt"),
        ] {
            let item = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(item_key))
                .unwrap_or_else(|| panic!("X-242: `{item_key}` must render inside open menu"));
            assert_eq!(
                item.role, "button",
                "X-242: `{item_key}` must expose role button"
            );
            assert!(
                item.focusable,
                "X-242: `{item_key}` must be a Tab stop"
            );
            let name = item.accessible_name.or(item.label).unwrap_or_default();
            assert!(
                !name.trim().is_empty() && name.starts_with(visible),
                "X-242: `{item_key}` name must start with {visible:?}, got {name:?}"
            );
        }

        let item_bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("send-mode-")))
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::LabelInNameMismatch
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            item_bad.is_empty(),
            "X-242: send-mode-* items must have zero a11y audit issues: {item_bad:#?}"
        );

        let mut reached_interrupt = false;
        for _ in 0..20 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("send-mode-interrupt") {
                reached_interrupt = true;
                break;
            }
        }
        assert!(
            reached_interrupt,
            "X-242: Tab inside menu must reach send-mode-interrupt; focus = {:?}",
            rt.presented_focus_key()
        );
        clock += 0.25;
        assert!(
            t105_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-242: focused send-mode-interrupt must paint the kit focus ring"
        );

        // Space selects Interrupt, closes the menu, and returns focus to the opener button.
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(" ".into()),
            mods: rune::Mods::NONE,
        });
        for _ in 0..6 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert_eq!(
            rt.state.app.send_mode,
            SendMode::Interrupt,
            "X-242: Space on send-mode-interrupt must select Interrupt"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("composer-send-mode-menu")),
            "X-242: selecting a send mode must close the menu"
        );
        assert_eq!(
            rt.presented_focus_key(),
            Some("composer-send-mode-segment"),
            "X-242: closing send-mode menu returns focus to its opener composer-send-mode-segment"
        );
    }
}
