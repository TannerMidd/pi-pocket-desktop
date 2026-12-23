mod layout_items;
mod palettes;
mod status_items;
mod themes;
mod toggles;

use pp_state::{PALETTES, ThemeLook};
use rune::{El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::layout_slots::Group;
use crate::ui::sheets_settings::widgets::sheet_toggle;

use self::layout_items::Section;

pub(crate) use self::palettes::launcher_swatch;
use self::palettes::render_palette_grid;
pub(crate) use self::palettes::render_setup_palettes;
pub(crate) use self::themes::ThemeUiState;
pub(crate) use self::toggles::apply_text_size;
use self::toggles::{render_conversation_controls, render_layout_controls, render_quote_controls};
use super::widgets::badge_pill;

// ---------------------------------------------------------------------------
// Appearance & Themes Modal
// ---------------------------------------------------------------------------

/// Real Appearance & Reading pane body reused by the unified Settings workspace.
pub(crate) fn render_appearance_pane(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let is_desktop_theme = s.theme_id == "desktop";
    let desktop_name = s
        .app
        .desktop_theme
        .as_ref()
        .map(|dt| dt.name.as_str())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or("System colors.toml");
    let resolved_theme = crate::theme_kit::PocketTheme::from_state(s);
    let look_label = s.active_look_label();
    let theme_context = if resolved_theme.is_desktop {
        format!("Desktop ({desktop_name}) · {look_label} look")
    } else {
        format!("{} · {look_label} look", resolved_theme.name)
    };

    // 1. Look selector cards (built-in Pocket / Lantern, plus usable stylesheet-only server looks: X-181)
    let active_server_look_id = s.active_server_look().map(|theme| theme.id.as_str());
    let mut look_grid = el()
        .key("look-grid")
        .w_full()
        .auto_fill_columns(240.0)
        .gap(12.0);
    for &look in ThemeLook::ALL {
        let active = active_server_look_id.is_none() && s.app.look == look;
        let card = col()
            .key(format!("look-card-{}", look.id()))
            .min_w(0.0)
            .padding(16.0)
            .gap(8.0)
            .radius(t.r_card)
            .fill(if active { t.brand_soft } else { t.card })
            .border(1.0, if active { t.brand.alpha(0.55) } else { t.hair })
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(6.0)
                    .items_center()
                    .justify_between()
                    .child(
                        text(look.label())
                            .font(k.ty.body_medium)
                            .color(if active { t.brand } else { t.text })
                            .truncate()
                            .fluid(),
                    )
                    .child(if active {
                        badge_pill("Active", t.brand, t.brand.alpha(0.18), k, t).a11y_hidden()
                    } else {
                        el()
                    }),
            )
            .child(
                text(look.description())
                    .font(k.ty.ui)
                    .color(t.muted)
                    .flow()
                    .a11y_hidden(),
            );
        look_grid = look_grid.child(sheet_toggle(
            card,
            look.label(),
            Some(look.description()),
            active,
            k,
            move |st: &mut DesktopState| {
                st.choose_look(look);
            },
        ));
    }
    if let Some(themes) = s.app.server_themes.as_deref() {
        for theme in themes.iter().filter(|theme| {
            theme.usable
                && !theme.css.is_empty()
                && !theme.has_palette()
                && ThemeLook::from_id(&theme.id).is_none()
        }) {
            let active = active_server_look_id == Some(theme.id.as_str());
            let label = theme.display_name().to_string();
            let desc = theme
                .description
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .unwrap_or("Server stylesheet look")
                .to_string();
            let id = theme.id.clone();
            let card = col()
                .key(format!("look-card-{}", theme.id))
                .min_w(0.0)
                .padding(16.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(if active { t.brand_soft } else { t.card })
                .border(1.0, if active { t.brand.alpha(0.55) } else { t.hair })
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .items_center()
                        .justify_between()
                        .child(
                            text(label.clone())
                                .font(k.ty.body_medium)
                                .color(if active { t.brand } else { t.text })
                                .truncate()
                                .fluid(),
                        )
                        .child(if active {
                            badge_pill("Active", t.brand, t.brand.alpha(0.18), k, t).a11y_hidden()
                        } else {
                            el()
                        }),
                )
                .child(
                    text(desc.clone())
                        .font(k.ty.ui)
                        .color(t.muted)
                        .flow()
                        .a11y_hidden(),
                );
            look_grid = look_grid.child(sheet_toggle(
                card,
                label,
                Some(desc.as_str()),
                active,
                k,
                move |st: &mut DesktopState| {
                    st.choose_server_look(&id);
                },
            ));
        }
    }

    let palette_grid = render_palette_grid(s, is_desktop_theme, desktop_name, k, t);
    let mut layout_controls = render_layout_controls(s, k, t);
    let more_layout_controls = layout_controls.split_off(5);
    let mut conversation_controls = render_conversation_controls(s, k, t);
    let conversation_extras = conversation_controls.split_off(3);
    let mut quote_controls = render_quote_controls(s, k, t);
    let mut quote_principal = Vec::new();
    if !quote_controls.is_empty() {
        quote_principal.push(quote_controls.remove(0));
    }

    let list_container = |children: Vec<El>| -> El {
        col()
            .w_full()
            .min_w(0.0)
            .gap(0.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .clip_rounded(t.r_card)
            .children(children)
    };

    let mut conversation_and_quotes = conversation_controls;
    conversation_and_quotes.extend(quote_principal);
    if !quote_controls.is_empty() {
        conversation_and_quotes.push(
            col()
                .key("appearance-quotes-section")
                .w_full()
                .min_w(0.0)
                .children(quote_controls),
        );
    }
    conversation_and_quotes.extend(conversation_extras);

    col()
        .key("appearance-pane")
        .w_full()
        .min_w(0.0)
        .padding(24.0)
        .gap(18.0)
        .child(
            col()
                .key("appearance-look-section")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .items_center()
                        .justify_between()
                        .gap(12.0)
                        .child(text("LOOK").font(k.ty.ui_medium).color(t.muted))
                        .child(
                            row()
                                .min_w(0.0)
                                .gap(8.0)
                                .items_center()
                                .child(
                                    text(theme_context)
                                        .key("appearance-active-theme")
                                        .font(k.ty.small)
                                        .color(t.muted)
                                        .truncate()
                                        .min_w(0.0),
                                )
                                .child(
                                    text("Saved per device")
                                        .font(k.ty.small)
                                        .color(t.muted)
                                        .shrink(),
                                ),
                        ),
                )
                .child(look_grid),
        )
        .child(
            col()
                .key("appearance-layout-section")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(text("LAYOUT & MOTION").font(k.ty.ui_medium).color(t.muted))
                .child(list_container(layout_controls)),
        )
        .child(
            col()
                .key("appearance-conversation-section")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(
                    text("CONVERSATION & QUOTES")
                        .key("appearance-quotes-heading")
                        .font(k.ty.ui_medium)
                        .color(t.muted),
                )
                .child(list_container(conversation_and_quotes)),
        )
        .child(
            col()
                .key("appearance-display-section")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(
                    text("DISPLAY & WORKSPACE")
                        .key("appearance-display-heading")
                        .font(k.ty.ui_medium)
                        .color(t.muted),
                )
                .child(list_container(more_layout_controls)),
        )
        .children(self::themes::render_server_themes(s, k, t))
        .child(
            col()
                .key("appearance-palettes-section")
                .w_full()
                .min_w(0.0)
                .gap(12.0)
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .items_center()
                        .justify_between()
                        .gap(12.0)
                        .child(
                            text(format!("PALETTES ({})", PALETTES.len()))
                                .font(k.ty.ui_medium)
                                .color(t.muted),
                        )
                        .child(
                            text("Hover any palette to preview live")
                                .font(k.ty.small)
                                .color(t.muted)
                                .truncate(),
                        ),
                )
                .child(palette_grid),
        )
        .child(self::status_items::render_status_items_section(s, k, t))
        .child(layout_items::render(Section::Composer, s, k, t))
        .child(layout_items::render(Section::Slot(Group::Topbar), s, k, t))
        .child(layout_items::render(Section::Slot(Group::Places), s, k, t))
        .child(layout_items::render(Section::Slot(Group::Reply), s, k, t))
}

#[cfg(test)]
mod t75_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use pp_protocol::types::{ServerEvent, ThemeInfo};
    use pp_state::{LauncherItemKind, ThemeLook, query_launcher};
    use rune::{Env, Runtime};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::PocketTheme;
    use crate::worker::{BackendCommand, BackendEvent};

    const THEMES_STANDARD: &str = r##"[
      {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
       "fonts": [], "rev": "r1", "usable": true},
      {"id": "lantern", "name": "Lantern", "builtIn": true, "css": ["/themes/lantern/r1/theme.css"],
       "colors": {"mode": "dark", "background": "#211e1b", "foreground": "#ddd3c4", "accent": "#d0a463"},
       "fonts": [], "rev": "r1", "usable": true},
      {"id": "cat", "name": "Cat", "builtIn": false, "css": [],
       "colors": {"mode": "dark", "background": "#1e1e2e", "foreground": "#cdd6f4", "accent": "#89b4fa"},
       "fonts": [], "rev": "c1", "usable": true}
    ]"##;

    const THEMES_CUSTOM_COLORS: &str = r##"[
      {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r2/theme.css"],
       "colors": {"mode": "dark", "background": "#123456", "foreground": "#e0e6ed", "accent": "#4aa3df"},
       "fonts": [], "rev": "r2", "usable": true},
      {"id": "lantern", "name": "Lantern", "builtIn": true, "css": ["/themes/lantern/r2/theme.css"],
       "fonts": [], "rev": "r2", "usable": true}
    ]"##;

    fn make_state(themes_json: Option<&str>) -> (DesktopState, UnboundedReceiver<BackendCommand>) {
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        let (tx, rx) = unbounded_channel();
        st.cmd_tx = Some(tx);
        if let Some(json) = themes_json {
            let list: Vec<ThemeInfo> = serde_json::from_str(json).expect("theme list parses");
            st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(list)));
        }
        (st, rx)
    }

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    fn drain(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[inline(never)]
    fn scenario_appearance_look_cards_and_b329b_palette() {
        let (mut st, _rx) = make_state(Some(THEMES_STANDARD));
        st.app.look = ThemeLook::Pocket;
        st.select_theme_id("gruvbox");
        let mut rt = run(st);
        assert_no_horizontal_overflow(&rt, "settings-workspace-scroll", "appearance with look cards");

        // Choosing Lantern brings Lantern's own folder colors.
        rt.click("look-card-lantern");
        rt.frame(3.0);
        assert_eq!(rt.state.app.look, ThemeLook::Lantern);
        assert_eq!(rt.state.theme_id, "lantern");
        let theme = PocketTheme::from_state(&rt.state);
        assert!(theme.spec.is_lantern);
        assert_eq!(theme.spec.bg, 0x211e1b, "Lantern's folder colors apply");

        // B3-29b server theme palette choice still works and keeps the Lantern look.
        rt.update(|_, tx| tx.scroll_center_in_instant("settings-workspace-scroll", "server-theme-cat"));
        rt.frame(3.4);
        rt.click("server-theme-cat");
        rt.frame(3.5);
        rt.update(|_, tx| tx.scroll_center_in_instant("settings-workspace-scroll", "server-theme-use-cat"));
        rt.frame(3.9);
        rt.click("server-theme-use-cat");
        rt.frame(4.0);
        assert_eq!(rt.state.app.look, ThemeLook::Lantern);
        assert_eq!(rt.state.theme_id, "cat");
        assert_eq!(PocketTheme::from_state(&rt.state).spec.bg, 0x1e1e2e);

        // Clicking the already-active Lantern look is a no-op (keeps the chosen palette).
        rt.update(|_, tx| tx.scroll_center_in_instant("settings-workspace-scroll", "look-card-lantern"));
        rt.frame(4.9);
        rt.click("look-card-lantern");
        rt.frame(5.0);
        assert_eq!(rt.state.app.look, ThemeLook::Lantern);
        assert_eq!(rt.state.theme_id, "cat");

        // Switching to Pocket (which has no folder colors) keeps the B3-29b palette.
        rt.update(|_, tx| tx.scroll_center_in_instant("settings-workspace-scroll", "look-card-pocket"));
        rt.frame(5.9);
        rt.click("look-card-pocket");
        rt.frame(6.0);
        assert_eq!(rt.state.app.look, ThemeLook::Pocket);
        assert_eq!(rt.state.theme_id, "cat");
        let theme = PocketTheme::from_state(&rt.state);
        assert!(!theme.spec.is_lantern);
        assert_eq!(theme.spec.bg, 0x1e1e2e);
    }

    #[inline(never)]
    fn scenario_launcher_state_choose_look() {
        let (mut st, mut rx) = make_state(Some(THEMES_STANDARD));
        st.app.active_modal = None;
        st.app.look = ThemeLook::Pocket;
        st.select_theme_id("desktop");
        drain(&mut rx);

        st.open_launcher("#lantern");
        let items = query_launcher(&st.app, &st.app.launcher_query);
        let look_idx = items
            .iter()
            .position(|item| matches!(item.kind, LauncherItemKind::Look(ThemeLook::Lantern)))
            .expect("launcher lists Lantern look");
        st.execute_launcher_item(look_idx);
        assert_eq!(st.app.look, ThemeLook::Lantern);
        assert_eq!(st.theme_id, "lantern");
        assert!(!st.app.launcher_open);
        assert_eq!(PocketTheme::from_state(&st).spec.bg, 0x211e1b);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|cmd| matches!(
                cmd,
                BackendCommand::SetDesktopThemePolling { enabled: false }
            )),
            "choosing a look with own colors turns off desktop polling: {cmds:?}"
        );
    }

    #[inline(never)]
    fn scenario_launcher_overlay_choose_look() {
        let (mut st, _rx) = make_state(Some(THEMES_STANDARD));
        st.app.active_modal = None;
        st.app.look = ThemeLook::Pocket;
        st.select_theme_id("gruvbox");
        st.open_launcher("#lantern");
        let mut rt = run(st);
        let row_key = rt
            .elements()
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key.as_deref())
            .find(|k| k.ends_with("-look:lantern"))
            .map(str::to_string)
            .expect("rendered launcher has a Lantern look row");
        rt.click(&row_key);
        rt.frame(3.0);
        assert_eq!(rt.state.app.look, ThemeLook::Lantern);
        assert_eq!(rt.state.theme_id, "lantern");
        assert!(!rt.state.app.launcher_open);
        assert_eq!(PocketTheme::from_state(&rt.state).spec.bg, 0x211e1b);
    }

    #[inline(never)]
    fn scenario_server_folder_custom_colors() {
        // Server lists lantern WITHOUT colors and pocket WITH custom colors.
        let (mut st, _rx) = make_state(Some(THEMES_CUSTOM_COLORS));
        st.app.look = ThemeLook::Pocket;
        st.select_theme_id("gruvbox");
        let mut rt = run(st);

        rt.click("look-card-lantern");
        rt.frame(3.0);
        assert_eq!(rt.state.app.look, ThemeLook::Lantern);
        assert_eq!(
            rt.state.theme_id, "gruvbox",
            "a look folder without colors keeps the active palette"
        );

        rt.click("look-card-pocket");
        rt.frame(4.0);
        assert_eq!(rt.state.app.look, ThemeLook::Pocket);
        assert_eq!(
            rt.state.theme_id, "pocket",
            "a look folder with server colors applies them"
        );
        assert_eq!(PocketTheme::from_state(&rt.state).spec.bg, 0x123456);
    }

    #[inline(never)]
    fn scenario_offline_fallback_applies_builtin_lantern() {
        // Offline / before `hello.themes` (server_themes = None): built-in Lantern still brings its colors.
        let (mut st, _rx) = make_state(None);
        st.app.look = ThemeLook::Pocket;
        st.select_theme_id("gruvbox");
        let mut rt = run(st);
        rt.click("look-card-lantern");
        rt.frame(3.0);
        assert_eq!(rt.state.app.look, ThemeLook::Lantern);
        assert_eq!(rt.state.theme_id, "lantern");
        assert_eq!(PocketTheme::from_state(&rt.state).spec.bg, 0x211e1b);
    }

    #[test]
    fn t75_x121_choose_look_applies_folder_colors() {
        scenario_appearance_look_cards_and_b329b_palette();
        scenario_launcher_state_choose_look();
        scenario_launcher_overlay_choose_look();
        scenario_server_folder_custom_colors();
        scenario_offline_fallback_applies_builtin_lantern();
    }

    #[test]
    fn t75_x121_look_cards_have_toggle_button_a11y() {
        let (mut st, _rx) = make_state(Some(THEMES_STANDARD));
        st.app.look = ThemeLook::Pocket;
        let rt = run(st);
        let els = rt.elements();
        let pocket = els
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("look-card-pocket"))
            .expect("look-card-pocket exists");
        let lantern = els
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("look-card-lantern"))
            .expect("look-card-lantern exists");
        assert_eq!(
            pocket.role, "button",
            "look-card-pocket must have role button"
        );
        assert_eq!(
            lantern.role, "button",
            "look-card-lantern must have role button"
        );
        assert!(pocket.focusable, "look-card-pocket must be Tab-focusable");
        assert!(lantern.focusable, "look-card-lantern must be Tab-focusable");
        let pocket_name = pocket
            .accessible_name
            .as_deref()
            .or(pocket.label.as_deref())
            .unwrap_or_default();
        let lantern_name = lantern
            .accessible_name
            .as_deref()
            .or(lantern.label.as_deref())
            .unwrap_or_default();
        assert_eq!(pocket_name, "Pocket");
        assert_eq!(lantern_name, "Lantern");
    }
}

#[cfg(test)]
mod t80_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use pp_protocol::types::{ServerEvent, ThemeInfo};
    use pp_state::ThemeLook;
    use rune::{Env, Runtime};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::{PocketTheme, ThemeFonts};
    use crate::worker::{BackendCommand, BackendEvent};

    const THEMES_WITH_STYLESHEET_LOOK: &str = r##"[
      {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
       "fonts": [], "rev": "r1", "usable": true},
      {"id": "lantern", "name": "Lantern", "builtIn": true, "css": ["/themes/lantern/r1/theme.css"],
       "colors": {"mode": "dark", "background": "#211e1b", "foreground": "#ddd3c4", "accent": "#d0a463"},
       "fonts": [], "rev": "r1", "usable": true},
      {"id": "gallery-look", "name": "Gallery Look",
       "description": "A stylesheet-only look from the gallery without colors.toml",
       "builtIn": false, "css": ["/themes/gallery-look/g1/theme.css"],
       "fonts": [], "typography": {"sans": "Pocket Inter", "mono": "Pocket Iosevka", "ligatures": true},
       "rev": "g1", "usable": true}
    ]"##;

    fn make_state() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        let (tx, rx) = unbounded_channel();
        st.cmd_tx = Some(tx);
        let list: Vec<ThemeInfo> =
            serde_json::from_str(THEMES_WITH_STYLESHEET_LOOK).expect("theme list parses");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(list)));
        (st, rx)
    }

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    fn drain(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn t80_x181_stylesheet_theme_applies() {
        let (mut st, mut rx) = make_state();
        st.app.look = ThemeLook::Pocket;
        st.select_theme_id("gruvbox");

        // 1. Stylesheet-only server theme's CSS must be requested so its `--o-*` tokens load.
        let asked: Vec<_> = drain(&mut rx)
            .into_iter()
            .filter_map(|cmd| match cmd {
                BackendCommand::LoadThemeStylesheets { sheets } => Some(sheets),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(
            asked.iter().any(|(id, rev, paths)| {
                id == "gallery-look"
                    && rev.as_deref() == Some("g1")
                    && paths == &vec!["/themes/gallery-look/g1/theme.css".to_string()]
            }),
            "X-181: stylesheet-only server theme must request its stylesheets: {asked:?}"
        );

        // Deliver stylesheet tokens for the stylesheet-only theme.
        let css = ":root { --o-bg: #112233; --o-accent: #ff6600; }";
        st.apply_backend_event(BackendEvent::ThemeStylesheetsLoaded {
            tokens: vec![(
                "gallery-look".into(),
                Some("g1".into()),
                pp_state::parse_css_tokens(css),
            )],
        });

        let mut rt = run(st);
        assert_no_horizontal_overflow(&rt, "settings-workspace-scroll", "appearance with stylesheet look");

        // 2. Stylesheet-only theme appears as a Look card with proper toggle button a11y.
        let card = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("look-card-gallery-look"))
            .expect("X-181: stylesheet-only theme must appear as a look choice (`look-card-gallery-look`)");
        assert_eq!(
            card.role, "button",
            "look-card-gallery-look must have role button"
        );
        assert!(
            card.focusable,
            "look-card-gallery-look must be Tab-focusable"
        );
        let name = card
            .accessible_name
            .as_deref()
            .or(card.label.as_deref())
            .unwrap_or_default();
        assert_eq!(name, "Gallery Look");

        // Before selecting Gallery Look, Gruvbox's colors are untouched.
        assert_eq!(PocketTheme::from_state(&rt.state).spec.bg, 0x282828);

        // 3. Clicking the look card applies the stylesheet-only theme's `--o-*` tokens and fonts
        //    while keeping the chosen palette (`gruvbox`).
        rt.click("look-card-gallery-look");
        rt.frame(3.0);
        assert_eq!(
            rt.state.theme_id, "gruvbox",
            "X-181: stylesheet-only look keeps the active palette"
        );
        let applied = PocketTheme::from_state(&rt.state);
        assert_eq!(
            applied.spec.bg, 0x112233,
            "X-181: stylesheet `--o-bg` must apply"
        );
        assert_eq!(
            applied.spec.accent, 0xff6600,
            "X-181: stylesheet `--o-accent` must apply"
        );
        assert_eq!(
            applied.spec.fg, 0xd4be98,
            "X-181: non-overridden tokens stay from Gruvbox"
        );
        let fonts = ThemeFonts::from_state(&rt.state);
        assert_eq!(fonts.sans, "Inter");
        assert_eq!(fonts.mono, "Iosevka, IBM Plex Mono");
        assert_eq!(fonts.ligatures, Some(true));
        assert_eq!(rt.state.theme_default_here().look, "gallery-look");

        // 4. Switching back to Pocket removes the stylesheet-only theme's token overrides.
        rt.click("look-card-pocket");
        rt.frame(4.0);
        assert_eq!(
            PocketTheme::from_state(&rt.state).spec.bg,
            0x282828,
            "X-181: choosing Pocket must clear the server look's token overrides"
        );

        // 5. Applying via the server theme row's "Use this look" button also works.
        rt.update(|_, tx| tx.scroll_center_in_instant("settings-workspace-scroll", "server-theme-gallery-look"));
        rt.frame(4.4);
        rt.click("server-theme-gallery-look");
        rt.frame(4.5);
        rt.update(|_, tx| tx.scroll_center_in_instant("settings-workspace-scroll", "server-theme-use-gallery-look"));
        rt.frame(4.9);
        rt.click("server-theme-use-gallery-look");
        rt.frame(5.0);
        assert_eq!(
            PocketTheme::from_state(&rt.state).spec.bg,
            0x112233,
            "X-181: server theme row button must apply stylesheet-only look"
        );
    }

    #[test]
    fn t80_x197_appearance_subtitle_names_server_palette() {
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        let (tx, _rx) = unbounded_channel();
        st.cmd_tx = Some(tx);
        let list: Vec<ThemeInfo> = serde_json::from_str(
            r##"[
              {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
               "fonts": [], "rev": "r1", "usable": true},
              {"id": "cat", "name": "Cat", "builtIn": false, "css": [],
               "colors": {"mode": "dark", "background": "#1e1e2e", "foreground": "#cdd6f4", "accent": "#89b4fa"},
               "fonts": [], "rev": "c1", "usable": true}
            ]"##,
        )
        .expect("theme list parses");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(list)));
        st.select_theme_id("gruvbox");
        st.use_server_theme("cat");
        let rt = run(st);
        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect();
        assert!(
            texts.iter().any(|t| t == "Cat · Pocket look"),
            "X-197: Appearance subtitle must name the active server palette (`Cat · Pocket look`), got: {texts:?}"
        );
    }

    #[test]
    fn session_details_switch_is_off_until_a_person_turns_it_on_and_is_saved() {
        let key = "appearance-session-details";
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        // Tall, so the switch is in view without a scroll.
        let size = (1280.0, 3000.0);
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        assert!(!rt.state.app.session_details, "off by default");
        let shows = |rt: &Runtime<DesktopState>, words: &str| {
            rt.elements().iter().any(|e| !e.exiting && e.text.as_deref() == Some(words))
        };
        assert!(shows(&rt, "Session details"));
        assert!(shows(&rt, "Show the folder and tags under each session title."));

        for (clock, want) in [(4.0, true), (6.0, false), (8.0, true)] {
            rt.click(key);
            rt.frame(clock);
            assert_eq!(rt.state.app.session_details, want);
            let saved = serde_json::to_vec(&rt.state.to_local_prefs()).unwrap();
            let mut restarted = DesktopState::default();
            restarted.hydrate_from_prefs(serde_json::from_slice(&saved).unwrap());
            assert_eq!(restarted.app.session_details, want, "kept after a restart");
        }
    }

    #[test]
    fn t132_x291_appearance_quote_controls() {
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.app.demo_mode = false;
        st.app.server_meta.pip = true;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        let mut rt = run(st);

        assert_no_horizontal_overflow(&rt, "settings-workspace-scroll", "X-291: appearance quotes section");

        let els = rt.elements();
        for (key, expected_name) in [
            ("appearance-quote-reply", "Reply to a passage"),
            ("appearance-quote-style-fade", "Fade"),
            ("appearance-quote-style-tint", "Tint"),
            ("appearance-quote-style-ghost", "Ghost"),
            ("appearance-quote-style-separate", "Separate"),
            ("appearance-ask-pip-quote", "Ask PiP about a passage"),
        ] {
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("X-291: Appearance must render `{key}`"));
            assert_eq!(el.role, "button", "{key} must use sheet_toggle role=button");
            assert!(el.focusable, "{key} must be Tab-focusable");
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or_default();
            assert_eq!(name, expected_name, "{key} accessible name");
        }

        // Scroll to the quotes section and interact with each control.
        let scroller = crate::text_flow::check::rect_of(&rt, "settings-workspace-scroll");
        for step in 0..12 {
            let bottom = crate::text_flow::check::rect_of(&rt, "appearance-ask-pip-quote");
            if bottom[1] + bottom[3] <= scroller[1] + scroller[3] - 8.0 {
                break;
            }
            rt.wheel(
                scroller[0] + scroller[2] * 0.5,
                scroller[1] + scroller[3] * 0.5,
                -200.0,
            );
            rt.frame(3.0 + f64::from(step) * 0.25);
        }

        rt.click("appearance-quote-style-tint");
        rt.frame(7.0);
        assert_eq!(rt.state.app.quote_style, pp_state::QuoteStyle::Tint);

        rt.click("appearance-ask-pip-quote");
        rt.frame(7.5);
        assert!(!rt.state.app.ask_pip_quote);

        rt.click("appearance-quote-reply");
        rt.frame(8.0);
        assert!(!rt.state.app.quote_reply);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("appearance-quote-style")),
            "X-291: turning Reply to a passage off hides Quotes in the message box (web appearance.js:928)"
        );

        // DesktopState -> LocalPrefs -> JSON -> DesktopState round-trip preserves all 3 fields.
        let snapshot = rt.state.to_local_prefs();
        let json = serde_json::to_vec(&snapshot).expect("serialize prefs");
        let parsed: pp_state::LocalPrefs =
            serde_json::from_slice(&json).expect("deserialize prefs");
        let mut hydrated = DesktopState::default();
        hydrated.hydrate_from_prefs(parsed);
        assert!(!hydrated.app.quote_reply);
        assert!(!hydrated.app.ask_pip_quote);
        assert_eq!(hydrated.app.quote_style, pp_state::QuoteStyle::Tint);

        // When PiP is unavailable, Ask PiP about a passage is hidden (web appearance.js:948).
        rt.update(|s, _| s.app.server_meta.pip = false);
        rt.frame(9.0);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("appearance-ask-pip-quote")),
            "X-291: Ask PiP about a passage is hidden when PiP is unavailable"
        );
    }
}

#[cfg(test)]
mod b3_29d_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use pp_state::{ActiveModal, ConnectionStatus};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::{from_value, json};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::a11y_budget_tests::{Counts, View, measure, measure_prefixes};

    fn busy_appearance_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.role = "owner".into();
        st.app.guard.available = true;
        st.app.guard.enabled = true;
        st.app.guard.ready = true;
        st.app.usage_snapshot = Some(
            from_value(json!({
                "at": 1,
                "providers": [{"id": "anthropic", "name": "Anthropic",
                    "windows": [{"tag": "5h", "label": "5 hours", "left": 58}]}]
            }))
            .expect("usage snapshot"),
        );
        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.agent.context_window = Some(200_000);
            room.stats.context_tokens = Some(84_000);
            room.stats.ttft_ms = Some(1100);
            room.stats.tokens_per_sec = Some(64.0);
            room.stats.cache_rate = Some(0.61);
            room.header.spend.spent = 12.4;
            room.header.spend.budget = Some(50.0);
            room.schedules = from_value(json!([{"id": "s1"}])).expect("schedules");
        }
        st.app.active_session = Some(101);
        st.app.active_modal = Some(ActiveModal::Appearance);
        st
    }

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        run_at(st, (1280.0, 800.0))
    }

    fn run_at(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    #[test]
    fn appearance_keeps_header_above_inset_scrolling_grid() {
        for viewport in [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)] {
            let mut rt = run_at(busy_appearance_state(), viewport);
            let panel = rect_of(&rt, "settings-workspace-panel");
            let scroll = rect_of(&rt, "settings-workspace-scroll");
            let grid = rect_of(&rt, "look-grid");
            let close = rect_of(&rt, "settings-workspace-back");
            assert_no_horizontal_overflow(&rt, "settings-workspace-panel", "appearance");
            assert!(panel[2] >= 720.0 && panel[2] <= viewport.0 - 48.0);
            assert!(
                (panel[2] - 1040.0_f32.min(viewport.0 - 48.0)).abs() <= 1.0,
                "workspace width formula at {viewport:?}: {panel:?}"
            );
            assert!(
                (panel[3] - 820.0_f32.min(viewport.1 - 48.0)).abs() <= 1.0,
                "workspace height formula at {viewport:?}: {panel:?}"
            );
            assert!(grid[0] - scroll[0] >= 24.0 && scroll[2] - grid[2] >= 48.0);
            assert!(close[1] + close[3] <= scroll[1]);
            rt.wheel(scroll[0] + 12.0, scroll[1] + 80.0, -160.0);
            rt.frame(2.0);
            assert!(rect_of(&rt, "look-grid")[1] < grid[1]);
            assert_eq!(rect_of(&rt, "settings-workspace-back"), close);
        }
    }

    fn scroll_into_view(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        let scroller = rect_of(rt, "settings-workspace-scroll");
        let cx = scroller[0] + scroller[2] * 0.5;
        let cy = scroller[1] + scroller[3] * 0.5;
        for _ in 0..40 {
            let Some(r) = rect_opt(rt, key) else {
                break;
            };
            let top = scroller[1] + 8.0;
            let bottom = scroller[1] + scroller[3] - 8.0;
            if r[1] >= top && r[1] + r[3] <= bottom {
                break;
            }
            let dy = if r[1] < top { 180.0 } else { -180.0 };
            rt.wheel(cx, cy, dy);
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

    fn tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64, ring_color: Color) {
        let mut reached = false;
        let mut count = 0usize;
        for step in 1..=400 {
            press_key(rt, Key::Tab, clock);
            count = step;
            if rt.presented_focus_key() == Some(target) {
                reached = true;
                break;
            }
        }
        println!("b3_29d tab_to `{target}`: {count} tabs (reached={reached})");
        assert!(
            reached,
            "B3-29d: Tab must reach `{target}` within 400 steps; last focused = {:?}",
            rt.presented_focus_key()
        );
        *clock += 0.25;
        assert!(
            has_kit_focus_ring(rt, *clock, ring_color),
            "B3-29d: focused `{target}` must paint the kit focus ring"
        );
    }

    fn rect_opt(rt: &Runtime<DesktopState>, key: &str) -> Option<[f32; 4]> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .map(|e| e.rect)
    }

    #[test]
    fn layout_slots_editor_shows_fixed_controls_and_saves_each_group_separately() {
        use crate::ui::layout_slots::Group;
        for viewport in [(860.0, 620.0), (1440.0, 900.0)] {
            let mut rt = run_at(busy_appearance_state(), viewport);
            let mut clock = 2.0;
            for (group, slug) in [
                ("topbar", "menu"),
                ("topbar", "pip-close"),
                ("reply", "more"),
            ] {
                assert!(rect_opt(&rt, &format!("appearance-{group}-row-core-{slug}")).is_some());
                assert!(rect_opt(&rt, &format!("appearance-{group}-toggle-core-{slug}")).is_none());
                assert!(rect_opt(&rt, &format!("appearance-{group}-up-core-{slug}")).is_none());
            }
            let groups = [
                (Group::Topbar, "topbar", "changes", "files"),
                (Group::Places, "places", "changes", "find"),
                (Group::Reply, "reply", "react", "time"),
            ];
            for (slot, section, earlier, hide) in groups {
                for key in [
                    format!("appearance-{section}-up-core-{earlier}"),
                    format!("appearance-{section}-toggle-core-{hide}"),
                ] {
                    scroll_into_view(&mut rt, &key, &mut clock);
                    rt.click(&key);
                    clock += 0.25;
                    rt.frame(clock);
                }
                let layout = slot.layout(&rt.state);
                assert_eq!(layout.order[0], format!("core:{earlier}"));
                assert!(layout.hidden.contains(&format!("core:{hide}")));
                let key = format!("appearance-{section}-section");
                assert_no_horizontal_overflow(&rt, &key, "custom layout editor");
            }
            let prefs = rt.state.to_local_prefs();
            let mut restored = DesktopState::new_with_demo(None, None, true);
            restored.hydrate_from_prefs(prefs);
            for (slot, _, _, _) in groups {
                assert_eq!(slot.layout(&rt.state), slot.layout(&restored));
            }
            for (slot, section, _, _) in groups.into_iter().rev() {
                let key = format!("appearance-{section}-reset");
                scroll_into_view(&mut rt, &key, &mut clock);
                rt.click(&key);
                clock += 0.25;
                rt.frame(clock);
                assert!(slot.layout(&rt.state).is_empty());
                assert!(rect_opt(&rt, &key).is_none());
                if slot != Group::Topbar {
                    assert_eq!(rt.state.app.topbar_layout, restored.app.topbar_layout);
                }
            }
        }
    }

    #[inline(never)]
    fn scenario_reset_restores_default() {
        let st = busy_appearance_state();
        let mut rt = run(st);
        let mut clock = 3.0;

        // Initially unchanged: Reset is not shown, Cache is visible, Usage is left of Spend.
        assert!(
            rect_opt(&rt, "appearance-status-reset").is_none(),
            "B3-29d: Reset must be hidden until status line items change"
        );
        assert!(
            rect_opt(&rt, "status-cache").is_some(),
            "B3-29d: status-cache should render before hiding"
        );
        let usage_before = rect_opt(&rt, "status-usage-pill").expect("usage pill before");
        let spend_before = rect_opt(&rt, "status-spend").expect("spend pill before");
        assert!(usage_before[0] < spend_before[0]);

        // Scroll to the Status line items section and hide Cache + move Spend up before Usage.
        assert!(
            rect_opt(&rt, "appearance-status-toggle-core-cache").is_some(),
            "B3-29d: Appearance must render `appearance-status-toggle-core-cache`"
        );
        scroll_into_view(&mut rt, "appearance-status-toggle-core-cache", &mut clock);
        rt.click("appearance-status-toggle-core-cache");
        clock += 0.25;
        rt.frame(clock);
        clock += 0.25;
        rt.frame(clock);

        scroll_into_view(&mut rt, "appearance-status-up-core-spend", &mut clock);
        rt.click("appearance-status-up-core-spend");
        clock += 0.25;
        rt.frame(clock);
        clock += 0.25;
        rt.frame(clock);

        assert!(
            rect_opt(&rt, "status-cache").is_none(),
            "B3-29d: toggling Cache off in Appearance must hide status-cache live"
        );
        let usage_moved = rect_opt(&rt, "status-usage-pill").expect("usage pill after move");
        let spend_moved = rect_opt(&rt, "status-spend").expect("spend pill after move");
        assert!(
            spend_moved[0] < usage_moved[0],
            "B3-29d: moving Spend up must place status-spend ({}) left of status-usage-pill ({})",
            spend_moved[0],
            usage_moved[0]
        );
        assert!(
            rect_opt(&rt, "appearance-status-reset").is_some(),
            "B3-29d: Reset button must appear once status line items change"
        );

        // Round-trip persistence check before reset.
        let saved = rt.state.to_local_prefs();
        let raw = serde_json::to_value(&saved).expect("prefs serialize");
        assert!(
            raw.get("statusHidden").is_some() && raw.get("statusOrder").is_some(),
            "B3-29d: custom status layout must serialize into LocalPrefs, got {raw}"
        );

        // Click Reset: defaults restored, Reset hides again.
        scroll_into_view(&mut rt, "appearance-status-reset", &mut clock);
        rt.click("appearance-status-reset");
        clock += 0.25;
        rt.frame(clock);
        clock += 0.25;
        rt.frame(clock);

        assert!(
            rect_opt(&rt, "appearance-status-reset").is_none(),
            "B3-29d: Reset button must hide again after restoring defaults"
        );
        assert!(
            rect_opt(&rt, "status-cache").is_some(),
            "B3-29d: Reset must restore hidden status-cache"
        );
        let usage_reset = rect_opt(&rt, "status-usage-pill").expect("usage pill after reset");
        let spend_reset = rect_opt(&rt, "status-spend").expect("spend pill after reset");
        assert!(
            usage_reset[0] < spend_reset[0],
            "B3-29d: Reset must restore default order (usage {} < spend {})",
            usage_reset[0],
            spend_reset[0]
        );
    }

    #[test]
    fn b3_29d_reset_restores_default() {
        scenario_reset_restores_default();
    }

    #[inline(never)]
    fn scenario_appearance_status_items_audit_and_keyboard() {
        // 1. Shared budget harness: zero issues in View::Appearance for our prefix, A11Y-13, and whole view.
        assert_eq!(
            measure_prefixes(View::Appearance, (1280.0, 800.0), &["appearance-status-"]),
            Counts::default(),
            "B3-29d: appearance-status-* must add 0 audit issues to View::Appearance"
        );
        assert_eq!(
            measure_prefixes(View::Appearance, (1280.0, 800.0), &["appearance-"]),
            Counts::default(),
            "B3-29d: appearance-* must keep 0 audit issues in View::Appearance"
        );
        assert_eq!(
            measure(View::Appearance, (1280.0, 800.0)),
            Counts::default(),
            "B3-29d: View::Appearance overall must have 0 audit issues"
        );

        // 2. Render Appearance modal, verify section, names, roles, 24pt targets, overflow, and keyboard.
        let st = busy_appearance_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st);
        let mut clock = 3.0;

        assert!(
            rect_opt(&rt, "appearance-status-section").is_some(),
            "B3-29d: Appearance must render `appearance-status-section`"
        );
        assert_no_horizontal_overflow(&rt, "settings-workspace-scroll", "B3-29d appearance status items");

        let expected_controls = [
            (
                "appearance-status-toggle-core-context",
                "Context in the status line",
                false,
            ),
            ("appearance-status-up-core-context", "Move Context up", true),
            (
                "appearance-status-down-core-context",
                "Move Context down",
                false,
            ),
            (
                "appearance-status-toggle-core-here",
                "People here in the status line",
                false,
            ),
            (
                "appearance-status-up-core-here",
                "Move People here up",
                false,
            ),
            (
                "appearance-status-down-core-here",
                "Move People here down",
                true,
            ),
            (
                "appearance-status-toggle-core-speed",
                "Reply speed in the status line",
                false,
            ),
            (
                "appearance-status-up-core-speed",
                "Move Reply speed up",
                true,
            ),
            (
                "appearance-status-toggle-core-cache",
                "Cache in the status line",
                false,
            ),
            (
                "appearance-status-toggle-core-spend",
                "Spend in the status line",
                false,
            ),
            ("appearance-status-up-core-spend", "Move Spend up", false),
            (
                "appearance-status-down-core-spend",
                "Move Spend down",
                false,
            ),
            (
                "appearance-status-toggle-desktop-help",
                "Keyboard shortcuts in the status line",
                false,
            ),
            (
                "appearance-status-down-desktop-help",
                "Move Keyboard shortcuts down",
                true,
            ),
        ];

        let els = rt.elements();
        for (key, expected_name, expect_disabled) in expected_controls {
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("B3-29d: missing `{key}` in Appearance"));
            assert_eq!(el.role, "button", "B3-29d: `{key}` must have role button");
            assert_eq!(
                el.disabled, expect_disabled,
                "B3-29d: `{key}` disabled state mismatch"
            );
            assert_eq!(
                el.focusable, !expect_disabled,
                "B3-29d: `{key}` focusable must match enabled state"
            );
            assert!(
                el.target[2] >= 24.0 - 0.1 && el.target[3] >= 24.0 - 0.1,
                "B3-29d: `{key}` hit target {:.1}x{:.1} pt must be >= 24x24 pt",
                el.target[2],
                el.target[3]
            );
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or_default();
            assert_eq!(name, expected_name, "B3-29d: `{key}` accessible name");
        }

        // Fixed items have no hide toggle or move arrows.
        for forbidden in [
            "appearance-status-toggle-core-connection",
            "appearance-status-up-core-connection",
            "appearance-status-toggle-core-guard",
            "appearance-status-up-core-guard",
        ] {
            assert!(
                rect_opt(&rt, forbidden).is_none(),
                "B3-29d: fixed slot must not render `{forbidden}`"
            );
        }

        // Keyboard Tab + Space on Cache toggle hides Cache and reveals Reset (which also passes audit).
        tab_to(
            &mut rt,
            "appearance-status-toggle-core-cache",
            &mut clock,
            ring_color,
        );
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        clock += 0.25;
        rt.frame(clock);
        assert!(
            rect_opt(&rt, "status-cache").is_none(),
            "B3-29d: Space on Cache switch must hide status-cache"
        );

        let reset = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("appearance-status-reset"))
            .expect("B3-29d: Reset button must appear after keyboard toggle");
        assert_eq!(reset.role, "button");
        assert!(reset.focusable);
        assert!(
            reset.target[2] >= 24.0 - 0.1 && reset.target[3] >= 24.0 - 0.1,
            "B3-29d: Reset hit target {:.1}x{:.1} pt must be >= 24x24 pt",
            reset.target[2],
            reset.target[3]
        );
        let reset_name = reset
            .accessible_name
            .as_deref()
            .or(reset.label.as_deref())
            .unwrap_or_default();
        assert!(
            reset_name.starts_with("Reset"),
            "B3-29d: Reset name {reset_name:?} must start with 'Reset'"
        );

        let bad_after: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("appearance-status-"))
                    && matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                            | A11yAuditRule::UnnamedImage
                            | A11yAuditRule::DuplicateSiblingName
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad_after.is_empty(),
            "B3-29d: appearance-status-* must have 0 audit issues after change, got {bad_after:#?}"
        );

        // Return on Reset restores defaults.
        tab_to(&mut rt, "appearance-status-reset", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        clock += 0.25;
        rt.frame(clock);
        assert!(
            rect_opt(&rt, "status-cache").is_some(),
            "B3-29d: Return on Reset must restore status-cache"
        );
    }

    #[test]
    fn b3_29d_appearance_status_items_pass_audit() {
        scenario_appearance_status_items_audit_and_keyboard();
    }
}
