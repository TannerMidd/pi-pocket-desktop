mod agy_defaults;
mod capabilities;
mod discover;
mod gallery_state;
mod hush;
mod inspector;
mod installed;
mod settings_form;
mod share_view;
mod source_view;
mod updates;
mod widgets;

pub(crate) use self::gallery_state::GalleryUiState;

use pp_state::AppAction;
use rune::{Color, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};
use crate::ui::{icons, motion};

pub use self::agy_defaults::render_agy_defaults_sheet;
use self::discover::render_discover_tab;
use self::installed::render_installed_tab;
use self::share_view::render_share_view;
use self::source_view::render_source_view;
use self::updates::render_updates_tab;
use self::widgets::{badge_pill, secondary_icon_button};

pub(crate) use self::hush::{
    HushSheetState, LOCAL_CLASSIFIER_SPEC, open_hush_sheet, open_pocket_models_sheet,
    render_hush_modal,
};

/// Full-parity 960×640 Extensions Manager, Dynamic Extension Settings Schema Editor,
/// Lancet Guard Installer, and Community Extension Gallery Hub modal card.
pub fn render_extensions_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>().into_owned();

    let header = render_header(s, k, &t);
    let body = if s.gallery_ui.source_open.is_some() {
        render_source_view(s, k, &t)
    } else if s.gallery_ui.share_open.is_some() {
        render_share_view(s, k, &t)
    } else {
        match s.ext_tab {
            1 => render_discover_tab(s, k, &t),
            2 => render_updates_tab(s, k, &t),
            _ => render_installed_tab(s, k, &t),
        }
    };

    col()
        .key("extensions-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(body)
}

// ---------------------------------------------------------------------------
// Top Header & 3-Tab Switcher
// ---------------------------------------------------------------------------

fn render_header(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let (enabled_count, total_count) = s.app.extensions.as_ref().map_or((0, 0), |ext| {
        let enabled = ext.modules.iter().filter(|m| m.enabled).count();
        (enabled, ext.modules.len())
    });
    let installed_badge = if total_count > 0 {
        format!("{enabled_count}/{total_count}")
    } else {
        "0".to_string()
    };

    let discover_count = s.app.gallery_index.as_ref().map_or(0, |g| g.entries.len());

    let updates_count = s.app.gallery_index.as_ref().map_or(0, |g| {
        g.installed
            .iter()
            .filter(|item| item.update.is_some())
            .count()
    });

    let tab_btn =
        |idx: u8, label: &'static str, badge: String, badge_fg: Color, badge_bg: Color| -> El {
            let active = s.ext_tab == idx;
            let name = format!("{label} {badge}");
            let body = row()
                .key(format!("ext-tab-{idx}"))
                .min_h(36.0)
                .px(13.0)
                .py(7.0)
                .gap(7.0)
                .items_center()
                .radius(t.r_control)
                .fill(if active {
                    t.brand_soft
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if active {
                        t.brand.alpha(0.5)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .child(text(label).font(k.ty.ui_medium).color(if active {
                    t.brand
                } else {
                    t.text
                }))
                .child(badge_pill(&badge, badge_fg, badge_bg, k, t));
            sheet_toggle(body, name, None, active, k, move |st: &mut DesktopState| {
                st.ext_tab = idx;
                st.gallery_ui.close_subview();
            })
        };

    let updates_fg = if updates_count > 0 { t.warn } else { t.muted };
    let updates_bg = if updates_count > 0 {
        t.warn_soft
    } else {
        t.card
    };

    let tabs = row()
        .key("ext-header-tabs")
        .gap(4.0)
        .items_center()
        .child(tab_btn(
            0,
            "Installed",
            installed_badge,
            if s.ext_tab == 0 { t.brand } else { t.muted },
            if s.ext_tab == 0 {
                t.brand.alpha(0.18)
            } else {
                t.card
            },
        ))
        .child(tab_btn(
            1,
            "Discover",
            discover_count.to_string(),
            if s.ext_tab == 1 { t.brand } else { t.muted },
            if s.ext_tab == 1 {
                t.brand.alpha(0.18)
            } else {
                t.card
            },
        ))
        .child(tab_btn(
            2,
            "Updates",
            updates_count.to_string(),
            updates_fg,
            updates_bg,
        ));

    let refresh_btn = secondary_icon_button(
        "ext-modal-refresh",
        &icons::RELOAD,
        13.5,
        "Refresh",
        k,
        t,
        |st| {
            st.dispatch(AppAction::LoadExtensions);
            st.dispatch(AppAction::LoadGallery { refresh: true });
        },
    );

    let close_btn = sheet_button(
        row()
            .key("ext-modal-close")
            .size(36.0, 36.0)
            .center()
            .radius(t.r_control)
            .motion(motion::control())
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .help("Close")
            .child(icons::svg(&icons::CLOSE, 16.0, t.muted).a11y_hidden()),
        "Close Extensions & Gallery",
        false,
        k,
        |st: &mut DesktopState| {
            st.app.active_modal = None;
            st.ext_confirm_toggle = None;
            st.gallery_ui.close_subview();
            st.gallery_ui.close_index_editor();
        },
    );

    let icon_badge = el()
        .size(32.0, 32.0)
        .center()
        .radius(t.r_control)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.28))
        .child(icons::svg(&icons::SPARKLE, 16.0, t.brand));

    row()
        .key("ext-modal-header")
        .w_full()
        .px(28.0)
        .py(16.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icon_badge)
        .child(
            text("Extensions & Gallery")
                .font(k.ty.body_medium)
                .color(t.text),
        )
        .child(tabs)
        .child(el().grow(1.0))
        .child(refresh_btn)
        .child(close_btn)
}

#[cfg(test)]
mod a11y12_tests {
    use pp_state::{ActiveModal, AppAction, ConnectionStatus};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc::unbounded_channel;

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);
    const A11Y12_PREFIXES: &[&str] = &["ext-", "modal-close-", "sess-txt-"];

    fn owner_chat_state() -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        (st, rx)
    }

    fn settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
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

    fn find_live(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("AY-12: expected live element `{key}`"))
    }

    fn assert_button_props(rt: &Runtime<DesktopState>, key: &str, expected_name_prefix: &str) {
        let el = find_live(rt, key);
        assert_eq!(
            el.role, "button",
            "AY-12: `{key}` must expose role button, got {:?}",
            el.role
        );
        assert!(
            el.focusable,
            "AY-12: `{key}` must be a Tab stop (focusable = true)"
        );
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "AY-12: `{key}` hit target must be >= 24x24 pt, got {}x{}",
            el.target[2],
            el.target[3]
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            name.starts_with(expected_name_prefix),
            "AY-12: `{key}` accessible name {name:?} must start with {expected_name_prefix:?}"
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some(key)
                    && matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "AY-12: `{key}` must have zero a11y audit issues, got: {bad:#?}"
        );
    }

    fn tab_to(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
        ring_color: Color,
    ) {
        let mut reached = false;
        for _ in 0..64 {
            press_key(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target_key) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "AY-12: Tab must reach `{target_key}`; last focused = {:?}",
            rt.presented_focus_key()
        );
        *clock += 0.25;
        assert!(
            has_kit_focus_ring(rt, *clock, ring_color),
            "AY-12: focused `{target_key}` must paint the kit focus ring"
        );
    }

    #[inline(never)]
    fn collect_tab_stops(modal: ActiveModal) -> Vec<(String, String)> {
        let (mut st, _rx) = owner_chat_state();
        st.app.extensions = None;
        st.app.active_modal = Some(modal);
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        let mut seen: Vec<(String, String)> = Vec::new();
        for _ in 0..32 {
            press_key(&mut rt, Key::Tab, &mut clock);
            let Some(key) = rt.presented_focus_key().map(str::to_string) else {
                continue;
            };
            let name = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && !e.inert && e.key.as_deref() == Some(key.as_str()))
                .and_then(|e| e.accessible_name.or(e.label))
                .unwrap_or_default();
            if seen.first().is_some_and(|(k, _)| k == &key) {
                break;
            }
            if !seen.iter().any(|(k, _)| k == &key) {
                seen.push((key, name));
            }
        }
        seen
    }

    #[inline(never)]
    fn assert_active_modal_close(
        modal: ActiveModal,
        close_key: &str,
        expected_name: &str,
        activate: Key,
    ) {
        let (mut st, _rx) = owner_chat_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        st.app.active_modal = Some(modal);
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        assert_button_props(&rt, close_key, expected_name);
        tab_to(&mut rt, close_key, &mut clock, ring_color);
        press_key(&mut rt, activate, &mut clock);
        assert_eq!(
            rt.state.app.active_modal, None,
            "AY-12: activating `{close_key}` from keyboard must close the modal"
        );
    }

    #[inline(never)]
    fn assert_parity_overlay_close(overlay: Overlay, close_key: &str) {
        let (mut st, _rx) = owner_chat_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        st.overlay = Some(overlay);
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        assert_button_props(&rt, close_key, "Close");
        tab_to(&mut rt, close_key, &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.overlay, None,
            "AY-12: activating `{close_key}` with Return must close the parity overlay"
        );
    }

    #[test]
    fn a11y12_sheet_close_buttons_named_and_tab_stops() {
        assert_active_modal_close(
            ActiveModal::Extensions,
            "ext-modal-close",
            "Close Extensions & Gallery",
            Key::Enter,
        );
        assert_active_modal_close(
            ActiveModal::Extensions,
            "ext-modal-close",
            "Close Extensions & Gallery",
            Key::Text(" ".into()),
        );
        assert_active_modal_close(
            ActiveModal::Artifacts,
            "modal-close-All Artifacts",
            "Close All Artifacts",
            Key::Enter,
        );
        assert_active_modal_close(
            ActiveModal::PiSessions,
            "modal-close-Import Pi CLI Session",
            "Close Import Pi CLI Session",
            Key::Enter,
        );
        assert_active_modal_close(
            ActiveModal::SessionInstructions,
            "modal-close-Session Instructions",
            "Close Session Instructions",
            Key::Enter,
        );
        assert_active_modal_close(
            ActiveModal::CompactCustom,
            "modal-close-Compact with Instructions",
            "Close Compact with Instructions",
            Key::Text(" ".into()),
        );
        assert_active_modal_close(
            ActiveModal::ResetHandoff,
            "modal-close-New Context with Handoff",
            "Close New Context with Handoff",
            Key::Enter,
        );

        // Parity modal frame sheets (row menu, Clean up, Find) must also keep named Tab-stop close buttons.
        assert_parity_overlay_close(Overlay::Find, "modal-close-Find in Session");
        assert_parity_overlay_close(
            Overlay::SessionCleanup,
            "modal-close-Clean up Archived Sessions",
        );
        let (st, _rx) = owner_chat_state();
        let first_session = st.app.sessions.first().expect("demo session");
        let row_menu_title = first_session
            .title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Session #{}", first_session.id));
        let first_id = first_session.id;
        drop(st);
        assert_parity_overlay_close(
            Overlay::SessionActions {
                session_id: first_id,
            },
            &format!("modal-close-{row_menu_title}"),
        );
    }

    #[inline(never)]
    fn check_extensions_tabs_and_buttons() {
        let (mut st, mut rx) = owner_chat_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        st.app.extensions = None;
        st.app.active_modal = Some(ActiveModal::Extensions);
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_no_horizontal_overflow(&rt, "extensions-modal-card", "extensions 1280x800");

        for (key, prefix) in [
            ("ext-tab-0", "Installed"),
            ("ext-tab-1", "Discover"),
            ("ext-tab-2", "Updates"),
            ("ext-modal-refresh", "Refresh"),
            ("ext-installed-retry", "Load extensions"),
        ] {
            assert_button_props(&rt, key, prefix);
        }

        // Tab to ext-installed-retry and activate with Space.
        tab_to(&mut rt, "ext-installed-retry", &mut clock, ring_color);
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        assert!(
            matches!(
                rx.try_recv(),
                Ok(BackendCommand::App(AppAction::LoadExtensions))
            ),
            "AY-12: Space on `ext-installed-retry` must dispatch LoadExtensions"
        );

        // Tab to ext-modal-refresh and activate with Return.
        tab_to(&mut rt, "ext-modal-refresh", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        let mut saw_ext = false;
        let mut saw_gallery = false;
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                BackendCommand::App(AppAction::LoadExtensions) => saw_ext = true,
                BackendCommand::App(AppAction::LoadGallery { refresh: true }) => {
                    saw_gallery = true;
                }
                _ => {}
            }
        }
        assert!(
            saw_ext && saw_gallery,
            "AY-12: Return on `ext-modal-refresh` must reload extensions and gallery"
        );

        // Tab to ext-tab-1 and press Return -> switches to Discover (1).
        tab_to(&mut rt, "ext-tab-1", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.ext_tab, 1,
            "AY-12: Return on `ext-tab-1` must switch to Discover"
        );

        // Tab to ext-tab-2 and press Space -> switches to Updates (2).
        tab_to(&mut rt, "ext-tab-2", &mut clock, ring_color);
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.ext_tab, 2,
            "AY-12: Space on `ext-tab-2` must switch to Updates"
        );
    }

    #[inline(never)]
    fn check_session_text_buttons(cancel_with_space: bool) {
        let (mut st, mut rx) = owner_chat_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        st.app.active_modal = Some(ActiveModal::SessionInstructions);
        st.instructions_edit.replace_text("Keep responses short.");
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_no_horizontal_overflow(&rt, "session-text-modal-card", "session text 1280x800");

        assert_button_props(&rt, "sess-txt-cancel", "Cancel");
        assert_button_props(&rt, "sess-txt-submit", "Save Instructions");

        if cancel_with_space {
            tab_to(&mut rt, "sess-txt-cancel", &mut clock, ring_color);
            press_key(&mut rt, Key::Text(" ".into()), &mut clock);
            assert_eq!(
                rt.state.app.active_modal, None,
                "AY-12: Space on `sess-txt-cancel` must close the sheet"
            );
        } else {
            tab_to(&mut rt, "sess-txt-submit", &mut clock, ring_color);
            press_key(&mut rt, Key::Enter, &mut clock);
            assert_eq!(
                rt.state.app.active_modal, None,
                "AY-12: Return on `sess-txt-submit` must close the sheet"
            );
            assert!(
                matches!(
                    rx.try_recv(),
                    Ok(BackendCommand::App(AppAction::SetInstructions { .. }))
                ),
                "AY-12: Return on `sess-txt-submit` must dispatch SetInstructions"
            );
        }
    }

    #[test]
    fn a11y12_extension_tabs_and_session_text_buttons_are_tab_stops() {
        check_extensions_tabs_and_buttons();
        check_session_text_buttons(true);
        check_session_text_buttons(false);

        for view in [
            View::Extensions,
            View::Artifacts,
            View::PiSessions,
            View::SessionInstructions,
        ] {
            let got = measure_prefixes(view, VIEW, A11Y12_PREFIXES);
            assert_eq!(
                got,
                Counts::default(),
                "AY-12: {view:?} must have zero a11y issues on {A11Y12_PREFIXES:?}, got {got:?}"
            );
        }

        for (label, modal) in [
            ("Extensions", ActiveModal::Extensions),
            ("Artifacts", ActiveModal::Artifacts),
            ("PiSessions", ActiveModal::PiSessions),
            ("SessionInstructions", ActiveModal::SessionInstructions),
        ] {
            let stops = collect_tab_stops(modal);
            eprintln!("AY-12 TAB STOPS [{label}] ({}): {stops:?}", stops.len());
            assert!(
                !stops.is_empty(),
                "AY-12: {label} modal must have at least one Tab stop"
            );
        }
    }

    #[test]
    fn desktop_dialog_extensions_header_targets_and_overflow_across_viewports() {
        for viewport in [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)] {
            for tab in [0_u8, 1, 2] {
                let (mut st, _rx) = owner_chat_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = tab;
                let mut rt =
                    Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
                let mut clock = 0.0;
                settle(&mut rt, &mut clock);

                let close = find_live(&rt, "ext-modal-close");
                assert!(
                    close.rect[2] >= 36.0 && close.rect[3] >= 36.0,
                    "Extensions close button must be >= 36x36 pt, got {:?}",
                    close.rect
                );
                let refresh = find_live(&rt, "ext-modal-refresh");
                assert!(
                    refresh.target[3] >= 36.0,
                    "Extensions Refresh button must be >= 36 pt tall, got {:?}",
                    refresh.target
                );
                let active_tab = find_live(&rt, &format!("ext-tab-{tab}"));
                assert!(
                    active_tab.target[3] >= 36.0,
                    "Extensions tab button must be >= 36 pt tall, got {:?}",
                    active_tab.target
                );
                assert_no_horizontal_overflow(
                    &rt,
                    "extensions-modal-card",
                    &format!("Extensions tab {tab} at {viewport:?}"),
                );
            }
        }
    }
}
