use std::cell::Cell;
use std::rc::Rc;

use pp_state::SendMode;
use rune::{Align, Color, Cursor, El, Side, col, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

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

fn toggle_mode_menu(s: &DesktopState) {
    let next = !MODE_MENU_OPEN.get();
    if next {
        MODE_MENU_FALLBACK.set(!s.workspace_had_focus && s.app.active_session.is_some());
    }
    set_mode_menu_open(next);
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

    let trigger = row()
        .key("composer-send-mode-segment")
        .role("button")
        .label(format!("Send as: {active_label}"))
        .help(active_help)
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(28.0)
        .gap(4.0)
        .px(9.0)
        .radius(t.r_pill)
        .fill(trigger_fill)
        .hover_fill(trigger_hover)
        .border(1.0, trigger_border)
        .on_press(|s: &mut DesktopState| toggle_mode_menu(s))
        .child(
            text(active_label)
                .font(k.ty.small_medium)
                .color(label_fg),
        )
        .child(icons::svg(&icons::CHEVRON_DOWN, 11.0, caret_fg));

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

            let mut item = row()
                .key(format!("send-mode-{}", mode.as_api_str()))
                .role("menuitem")
                .label(format!("Send mode: {short_label}"))
                .help(tip)
                .cursor(Cursor::Pointer)
                .hit()
                .w_full()
                .items_center()
                .gap(8.0)
                .px(9.0)
                .py(6.0)
                .radius(t.r_row)
                .fill(item_fill)
                .hover_fill(item_hover)
                .on_press(move |s: &mut DesktopState| {
                    s.app.send_mode = mode;
                    set_mode_menu_open(false);
                })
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
                        .child(text(tip).font(k.ty.text_xsmall).color(t.muted).flow()),
                );

            if is_active {
                item = item.child(icons::svg(&icons::CHECK, 13.0, active_fg));
            }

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
}
