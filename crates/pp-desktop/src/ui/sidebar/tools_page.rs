
use pp_state::{InspectorTab, RailDestination};
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::{DesktopState, RAIL_PIN_IDS};
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_toggle;


pub(crate) enum ToolTrailing {
    None,
    Count(usize),
    Keycap(String),
    Toggle {
        active: bool,
        active_label: &'static str,
    },
    Mode(String),
}

pub(crate) fn render_sidebar_section_label(label: &str, top_pad: bool, t: &PocketTokens) -> El {
    el().w_full()
        .pt(if top_pad { 12.0 } else { 4.0 })
        .pb(4.0)
        .px(10.0)
        .child(
            text(label)
                .font(TextStyle::new(10.5, 620.0).lh(14.0).tracking(0.6))
                .color(t.faint),
        )
}

pub(crate) fn sidebar_action_row(
    key: &'static str,
    icon: &'static Icon,
    title: &str,
    subtitle: Option<&str>,
    is_active: bool,
    t: &PocketTokens,
) -> El {
    let icon_color = if is_active { t.brand } else { t.muted };
    let title = text(title)
        .font(TextStyle::new(12.5, 540.0).lh(16.0))
        .color(t.text)
        .truncate()
        .shrink()
        .min_w(0.0);
    let label = if let Some(subtitle) = subtitle {
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(1.5)
            .child(title)
            .child(
                text(subtitle)
                    .font(TextStyle::new(11.0, 420.0).lh(14.5))
                    .color(t.muted)
                    .truncate()
                    .shrink()
                    .min_w(0.0)
                    .a11y_hidden(),
            )
    } else {
        title.grow(1.0)
    };

    row()
        .key(key)
        .w_full()
        .min_h(46.0) // Keep the original two-line hit target.
        .px(10.0)
        .py(7.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(if is_active {
            t.card
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(
            el().w(18.0)
                .center()
                .child(icons::svg(icon, 15.0, icon_color).a11y_hidden()),
        )
        .child(label)
}

fn tools_group(title: &str, first: bool, t: &PocketTokens) -> El {
    col()
        .w_full()
        .px(10.0)
        .pt(if first { 14.0 } else { 12.0 })
        .pb(10.0)
        .children((!first).then(|| el().w_full().h(1.0).fill(t.hair)))
        .child(
            el().pt(if first { 0.0 } else { 18.0 }).child(
                text(title)
                    .font(TextStyle::new(12.0, 600.0).lh(16.0))
                    .color(t.muted),
            ),
        )
}

fn tools_row(
    key: impl Into<String>,
    icon: &'static Icon,
    title: &str,
    active: bool,
    t: &PocketTokens,
) -> El {
    row()
        .key(key.into())
        .w_full()
        .h(44.0)
        .px(10.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_row)
        .child(icons::svg(icon, 20.0, if active { t.brand } else { t.muted }).a11y_hidden())
        .child(
            text(title)
                .font(TextStyle::new(13.5, 400.0).lh(18.0))
                .color(t.text)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

pub(crate) fn render_tool_row(
    key: &'static str,
    icon: &'static Icon,
    title: &str,
    description: &str,
    trailing: ToolTrailing,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let toggle_state = match trailing {
        ToolTrailing::Toggle { active, .. } => Some(active),
        _ => None,
    };
    let is_active = toggle_state == Some(true);
    let shortcut = match &trailing {
        ToolTrailing::Keycap(chord) => Some(chord.clone()),
        _ => None,
    };

    let mut r = tools_row(key, icon, title, is_active, t)
        .fill(if is_active { t.card } else { Color::TRANSPARENT })
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .focus_ring(2.0, 2.0, t.focus_ring);

    match trailing {
        ToolTrailing::None => {}
        ToolTrailing::Count(count) => {
            r = r.child(
                el().px(6.5)
                    .py(1.5)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .a11y_hidden()
                    .child(
                        text(count.to_string())
                            .font(TextStyle::new(10.5, 540.0).mono().lh(13.0))
                            .color(t.muted),
                    ),
            );
        }
        ToolTrailing::Keycap(chord) => {
            r = r.child(
                el().px(6.0)
                    .py(2.0)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .a11y_hidden()
                    .child(
                        text(chord)
                            .font(TextStyle::new(10.5, 540.0).mono().lh(13.0))
                            .color(t.muted),
                    ),
            );
        }
        ToolTrailing::Toggle {
            active,
            active_label,
        } => {
            if active {
                r = r.child(
                    row()
                        .px(7.0)
                        .py(2.0)
                        .gap(4.5)
                        .items_center()
                        .radius(t.r_pill)
                        .fill(t.brand_soft)
                        .a11y_hidden()
                        .child(el().size(5.5, 5.5).radius(t.r_round).fill(t.brand))
                        .child(
                            text(active_label)
                                .font(TextStyle::new(10.5, 560.0).lh(13.0))
                                .color(t.brand),
                        ),
                );
            }
        }
        ToolTrailing::Mode(mode_label) => {
            r = r.child(
                el().px(7.0)
                    .py(2.0)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .a11y_hidden()
                    .child(
                        text(mode_label)
                            .font(TextStyle::new(10.5, 520.0).lh(13.0))
                            .color(t.muted),
                    ),
            );
        }
    }

    // X-199: Tools rows are keyboard buttons (Tab stop, focus ring, Return and Space) so any
    // sheet they open returns focus to the row on close.
    let mut btn = headless::Button::new(r)
        .label(title)
        .description(description)
        .press_on_return(true)
        .on_press(on_click);
    if let Some(pressed) = toggle_state {
        btn = btn.pressed(pressed);
    }
    if let Some(chord) = shortcut {
        btn = btn.shortcut(chord);
    }
    btn.build()
}

fn place_rows(s: &DesktopState, t: &PocketTokens) -> Vec<El> {
    let mut rows = Vec::new();
    for place in crate::ui::layout_slots::places(s) {
        let toggle = |active| ToolTrailing::Toggle {
            active,
            active_label: "On",
        };
        let inspector = |tab| toggle(s.app.inspector == tab);
        let (key, icon, trailing) = match place.action {
            "toggle-files" => ("tool-files", &icons::FILE, inspector(InspectorTab::Files)),
            "toggle-changes" => (
                "tool-changes",
                &icons::DIFF,
                inspector(InspectorTab::Changes),
            ),
            "toggle-browser" => (
                "tool-browser",
                &icons::GLOBE,
                inspector(InspectorTab::Browser),
            ),
            "session-artifacts" => (
                "tool-session-artifacts",
                &icons::ARTIFACT,
                ToolTrailing::None,
            ),
            "chat-people" => ("tool-chat", &icons::CHAT, ToolTrailing::None),
            "find" => (
                "tool-find",
                &icons::SEARCH,
                ToolTrailing::Keycap(icons::mod_chord("F")),
            ),
            "launcher" => (
                "tool-launcher",
                &icons::COMMAND,
                ToolTrailing::Keycap(icons::mod_chord("K")),
            ),
            "branch-picker" => ("tool-branch", &icons::FORK, ToolTrailing::None),
            "toggle-pip" => ("tool-pip", &icons::PIP, toggle(s.is_pip_shown())),
            "toggle-peeks" => ("tool-peeks", &icons::GRID, toggle(s.peeks_enabled)),
            "design" => (
                "tool-design",
                &icons::ARTIFACT,
                inspector(InspectorTab::Design),
            ),
            _ => continue,
        };
        if rows.is_empty() {
            rows.push(tools_group("Places", false, t));
        }
        rows.push(render_tool_row(
            key,
            icon,
            place.item.label,
            place.description,
            trailing,
            t,
            move |st| st.run_named_action(place.action),
        ));
    }
    rows
}

pub(super) fn render_tools_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let resolved_theme = crate::theme_kit::PocketTheme::from_state(s);
    let close = headless::Button::new(
        el().key("sidebar-tools-close")
            .size(34.0, 34.0)
            .center()
            .radius(t.r_control)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .focus_ring(2.0, 2.0, t.focus_ring)
            .help("Back to Sessions")
            .child(icons::svg(&icons::CLOSE, 20.0, t.muted).a11y_hidden()),
    )
    .label("Close Tools")
    .press_on_return(true)
    .on_press(|st: &mut DesktopState, tx: &mut rune::Tx| {
        st.app.rail_dest = RailDestination::Sessions;
        st.app.sidebar_folded = false;
        tx.focus(format!("sidebar-tab-{}", st.app.sidebar_tab.label()), true);
    })
    .build();
    let header = row()
        .key("sidebar-tools-header")
        .w_full()
        .h(58.0)
        .px(20.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .items_center()
        .justify_between()
        .child(
            text("Tools")
                .font(TextStyle::new(18.0, 650.0).lh(22.0).tracking(-0.4))
                .color(t.text),
        )
        .child(close);

    let ext_count = s
        .app
        .extensions
        .as_ref()
        .map_or(s.app.server_meta.extensions.len(), |e| e.modules.len());

    let body_inner = col()
        .w_full()
        .px(10.0)
        .py(12.0)
        .child(tools_group("Workspace", true, t))
        .child(render_tool_row(
            "tool-settings",
            &icons::SLIDERS,
            "Settings & Auto-Compact",
            "Per-model auto-compact, guard, worktrees & limits",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("settings"),
        ))
        .child(render_tool_row(
            "tool-extensions",
            &icons::SPARKLE,
            "Extensions & Gallery",
            "Enable, configure & install extensions",
            ToolTrailing::Count(ext_count),
            t,
            |st: &mut DesktopState| st.run_named_action("extensions"),
        ))
        .children(crate::ui::overlays::is_owner(s).then(|| render_tool_row(
            "tool-set-up-features",
            &icons::SLIDERS,
            "Set up features",
            "Turn features on or off, one at a time",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("set-up-features"),
        )))
        .child(render_tool_row(
            "tool-providers",
            &icons::KEY,
            "Providers & Models",
            "API keys, OAuth sign-in & custom endpoints",
            ToolTrailing::Count(s.app.models.len()),
            t,
            |st: &mut DesktopState| st.run_named_action("providers"),
        ))
        .children(
            crate::ui::server_compat::server_feature_available(
                s,
                crate::ui::server_compat::ServerFeature::Usage,
            )
            .then(|| {
                render_tool_row(
                    "tool-usage-spend",
                    &icons::DOLLAR,
                    "Usage & Spend",
                    "Provider rate limits & session budgets",
                    ToolTrailing::None,
                    t,
                    |st: &mut DesktopState| st.run_named_action("usage-spend"),
                )
            }),
        )
        .children(s.app.action_available("memory").then(|| render_tool_row(
            "tool-memory",
            &icons::BOOK,
            "Memory & Lessons",
            "Project, global & session lessons",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("memory"),
        )))
        .children(s.app.action_available("schedules").then(|| render_tool_row(
            "tool-schedules",
            &icons::CLOCK,
            "Schedules & Automations",
            "Recurring prompts & timed checks",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("schedules"),
        )))
        .children(s.app.action_available("background").then(|| render_tool_row(
            "tool-background",
            &icons::TERMINAL,
            "Background Jobs",
            "Live command logs & supervision",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("background"),
        )))
        .children(s.app.action_available("artifacts").then(|| render_tool_row(
            "tool-artifacts",
            &icons::ARTIFACT,
            "All Artifacts",
            "Cross-session HTML, SVG & Markdown outputs",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("artifacts"),
        )))
        .children(s.app.action_available("widgets").then(|| render_tool_row(
            "tool-widgets",
            &icons::WIDGET,
            "All Widgets",
            "Reusable HTML across sessions",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("widgets"),
        )))
        .children(s.app.action_available("hooks").then(|| render_tool_row(
            "tool-hooks",
            &icons::WEBHOOK,
            "Hooks & Repo Watches",
            "Webhooks & GitHub repository triggers",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("hooks"),
        )))
        .child(render_tool_row(
            "tool-notifications",
            &icons::PULSE,
            "Notifications",
            if s.app.notify_prefs.enabled {
                "In-app pop-ups & OS alerts"
            } else {
                "In-app pop-ups · OS alerts off"
            },
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("notifications"),
        ))
        .children(crate::ui::sheets_relay::render_relay_tool_row(s, t))
        .children(crate::ui::sheets_sandbox::render_sandbox_tool_row(s, t))
        .child(render_tool_row(
            "tool-pi-sessions",
            &icons::FOLDER,
            "Import Pi CLI Session",
            "Continue terminal Pi sessions in Pocket",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("pi-sessions"),
        ))
        .child(render_tool_row(
            "tool-appearance",
            &icons::PALETTE,
            "Appearance & Themes",
            &format!("{} · {}", s.active_look_label(), resolved_theme.name),
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("appearance"),
        ))
        .child(render_tool_row(
            "tool-shortcuts",
            &icons::KEYBOARD,
            "Keyboard Shortcuts",
            "Quick-jump & workspace bindings",
            ToolTrailing::Keycap("?".to_string()),
            t,
            |st: &mut DesktopState| st.run_named_action("shortcuts"),
        ))
        .children(place_rows(s, t))
        .child(tools_group("Layout", false, t))
        .child(render_tool_row(
            "tool-tabs",
            &icons::GRID,
            "Session Tabs",
            "Numbered quick-switch tab bar",
            ToolTrailing::Toggle {
                active: s.app.show_session_tabs,
                active_label: "On",
            },
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-tabs"),
        ))
        .child(render_tool_row(
            "tool-thinking",
            &icons::EYE,
            "Thinking Blocks",
            "Cycle reasoning disclosure mode",
            ToolTrailing::Mode(s.app.thinking_mode.label().to_string()),
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-thinking"),
        ))
        .child(tools_group("Rail pins", false, t))
        .children(RAIL_PIN_IDS.iter().filter(|id| crate::ui::rail::rail_pin_available(s, id)).map(|id| {
            let (label, icon): (&str, &'static Icon) = match *id {
                "core:running" => ("Running now", &icons::PULSE),
                "core:subagents" => ("Subagents", &icons::FORK),
                "core:pip" => ("PiP", &icons::PIP),
                "core:peeks" => ("Peeks", &icons::GRID),
                "core:extensions" => ("Extensions", &icons::SPARKLE),
                "core:all-artifacts" => ("Artifacts", &icons::ARTIFACT),
                "core:widgets" => ("Widgets", &icons::WIDGET),
                _ => (id, &icons::PIN),
            };
            let pinned = s.is_rail_pinned(id);
            let pin_label = if pinned {
                format!("Unpin {label} from rail")
            } else {
                format!("Pin {label} to rail")
            };
            let id_owned = id.to_string();
            let toggle = sheet_toggle(
                row()
                    .key(format!("rail-pin-toggle-{id}"))
                    .size(24.0, 24.0)
                    .center()
                    .radius(t.r_control)
                    .fill(if pinned { t.brand_soft } else { t.card })
                    .hover_fill(k.c.hover)
                    .help(pin_label.clone())
                    .child(icons::svg(
                        &icons::PIN,
                        13.0,
                        if pinned { t.brand } else { t.muted },
                    )
                    .a11y_hidden()),
                pin_label,
                None,
                pinned,
                k,
                move |st: &mut DesktopState| {
                    st.toggle_rail_pin(&id_owned);
                },
            );
            tools_row(format!("rail-pin-row-{id}"), icon, label, false, t).child(toggle)
        }));

    let body = col()
        .key("sidebar-tools-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body_inner)
        .pocket_scroll_bar(k);

    col()
        .key("sidebar-tools-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(crate::ui::sidebar_surface(t))
        .child(header)
        .child(body)
}

#[cfg(test)]
mod t135_tests {
    use std::collections::HashMap;

    use pp_protocol::types::{DesktopTheme, ServerEvent, ThemeInfo};
    use pp_state::{RailDestination, ThemeLook};
    use rune::{Env, Runtime};
    use serde_json::Value;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendEvent;

    fn server_themes() -> Vec<ThemeInfo> {
        serde_json::from_str(
            r##"[
              {"id": "pocket", "name": "Pocket", "builtIn": true,
               "css": ["/themes/pocket/r1/theme.css"], "fonts": [], "rev": "r1", "usable": true},
              {"id": "swk-studio", "name": "SW-K Studio",
               "description": "Stylesheet-only server look",
               "builtIn": false, "css": ["/themes/swk-studio/s1/theme.css"],
               "fonts": [], "rev": "s1", "usable": true},
              {"id": "swk-pair", "name": "SW-K Pair",
               "description": "Server color pair",
               "builtIn": false, "css": [],
               "colors": {
                 "mode": "dark",
                 "background": "#0b1120",
                 "foreground": "#f1f5f9",
                 "accent": "#f97316",
                 "red": "#e11d48",
                 "yellow": "#eab308",
                 "green": "#10b981",
                 "cyan": "#06b6d4",
                 "blue": "#2563eb",
                 "magenta": "#a855f7"
               },
               "colorsLight": {
                 "mode": "light",
                 "background": "#f8fafc",
                 "foreground": "#0f172a",
                 "accent": "#0284c7",
                 "red": "#be123c",
                 "yellow": "#a16207",
                 "green": "#047857",
                 "cyan": "#0e7490",
                 "blue": "#1d4ed8",
                 "magenta": "#7e22ce"
               },
               "fonts": [], "rev": "p1", "usable": true}
            ]"##,
        )
        .expect("server themes parse")
    }

    fn custom_desktop_theme() -> DesktopTheme {
        let mut colors = HashMap::new();
        colors.insert("mode".into(), "dark".into());
        colors.insert("background".into(), "#191724".into());
        colors.insert("foreground".into(), "#e0def4".into());
        colors.insert("accent".into(), "#c4a7e7".into());
        colors.insert("red".into(), "#eb6f92".into());
        colors.insert("yellow".into(), "#f6c177".into());
        colors.insert("green".into(), "#9ccfd8".into());
        colors.insert("cyan".into(), "#31748f".into());
        colors.insert("blue".into(), "#56949f".into());
        colors.insert("magenta".into(), "#ea9a97".into());
        DesktopTheme {
            name: "Rose Pine".into(),
            stamp: "rose-pine-custom".into(),
            colors,
            ..DesktopTheme::default()
        }
    }

    fn is_descendant_of(all: &[rune::ElementInfo], mut idx: usize, anc: usize) -> bool {
        if idx == anc {
            return true;
        }
        while let Some(p) = all[idx].parent {
            if p == anc {
                return true;
            }
            idx = p;
        }
        false
    }

    fn find_a11y_node<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
        if node.get("key").and_then(Value::as_str) == Some(key) {
            return Some(node);
        }
        node.get("children")
            .and_then(Value::as_array)
            .and_then(|kids| kids.iter().find_map(|c| find_a11y_node(c, key)))
    }

    #[test]
    fn tools_on_home_and_chat_show_titles_and_trailing_controls_without_descriptions() {
        for home in [true, false] {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            if home {
                st.app.active_session = None;
            }
            st.app.sidebar_folded = false;
            st.app.rail_dest = RailDestination::Tools;
            st.app.show_session_tabs = true;
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1280.0, 800.0),
                Env::new(true, 1.0),
            );
            for step in 0..4 {
                rt.frame(step as f64 * 0.25);
            }
            let all = rt.elements();
            let a11y: Value = serde_json::from_str(&rt.accessibility_json().to_string()).unwrap();
            let page = all
                .iter()
                .position(|e| !e.exiting && e.key.as_deref() == Some("sidebar-tools-page"))
                .unwrap();
            let mut rows = std::collections::HashMap::new();
            for (i, row) in all.iter().enumerate() {
                let Some(key) = row.key.as_deref().filter(|key| key.starts_with("tool-")) else {
                    continue;
                };
                if row.exiting || !is_descendant_of(&all, i, page) {
                    continue;
                }
                assert!(row.focusable, "{key}");
                assert_eq!(row.target[3], 44.0, "{key}");
                assert_eq!(row.radius, 2.0, "{key}");
                let node = find_a11y_node(&a11y, key).unwrap();
                let desc = node["description"].as_str().unwrap();
                let texts: Vec<_> = all
                    .iter()
                    .enumerate()
                    .filter(|(j, e)| !e.exiting && is_descendant_of(&all, *j, i))
                    .filter_map(|(_, e)| e.text.as_deref())
                    .collect();
                assert_eq!(
                    texts.first().copied(),
                    row.accessible_name.as_deref(),
                    "{key}"
                );
                assert!(!texts.contains(&desc), "{key}: {texts:?}");
                rows.insert(key, texts);
            }
            assert_eq!(rows["tool-settings"], ["Settings & Auto-Compact"]);
            assert_eq!(rows["tool-shortcuts"], ["Keyboard Shortcuts", "?"]);
            assert_eq!(rows["tool-tabs"], ["Session Tabs", "On"]);
            assert_eq!(rows["tool-providers"].len(), 2);
            assert_eq!(rows["tool-thinking"].len(), 2);
            let close = all.iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("sidebar-tools-close"))
                .unwrap();
            assert!(close.focusable);
            assert_eq!(close.accessible_name.as_deref(), Some("Close Tools"));
            rt.click("sidebar-tools-close");
            rt.frame(1.0);
            rt.frame(1.25);
            assert_eq!(rt.state.app.rail_dest, RailDestination::Sessions);
            assert!(!rt.state.app.sidebar_folded);
            let tab_key = format!("sidebar-tab-{}", rt.state.app.sidebar_tab.label());
            assert_eq!(rt.presented_focus_key(), Some(tab_key.as_str()));
        }
    }

    #[test]
    fn account_keeps_the_switch_server_subtitle() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_folded = false;
        st.app.rail_dest = RailDestination::Account;
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        assert!(rt.elements().iter().any(|e| {
            !e.exiting
                && e.path.contains("account-connect-server")
                && e.text.as_deref() == Some("Choose local or remote Pi Pocket server")
        }));
    }

    #[inline(never)]
    fn rendered_tools_appearance_description(
        look: Result<ThemeLook, &str>,
        theme_id: &str,
        desktop: Option<DesktopTheme>,
    ) -> String {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.sidebar_folded = false;
        st.app.rail_dest = RailDestination::Tools;
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(server_themes())));
        st.app.desktop_theme = desktop;
        match look {
            Ok(builtin) => st.choose_look(builtin),
            Err(server_look) => st.choose_server_look(server_look),
        }
        st.select_theme_id(theme_id);

        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        assert_no_horizontal_overflow(&rt, "tool-appearance", "T-135 tools appearance row");

        let all = rt.elements();
        let row_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("tool-appearance"))
            .expect("tool-appearance row rendered");
        let visible = all
            .iter()
            .enumerate()
            .filter(|(idx, e)| !e.exiting && is_descendant_of(&all, *idx, row_idx))
            .filter_map(|(_, e)| e.text.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(visible, ["Appearance & Themes"]);

        let a11y: Value = serde_json::from_str(&rt.accessibility_json().to_string())
            .expect("valid accessibility json");
        find_a11y_node(&a11y, "tool-appearance")
            .and_then(|n| n.get("description"))
            .and_then(Value::as_str)
            .expect("appearance description")
            .to_string()
    }

    #[test]
    fn t135_x295_tools_appearance_description_names_active_theme() {
        struct Case {
            look: Result<ThemeLook, &'static str>,
            theme_id: &'static str,
            desktop: Option<DesktopTheme>,
            expected: &'static str,
            label: &'static str,
        }

        let cases = [
            Case {
                look: Err("swk-studio"),
                theme_id: "swk-pair",
                desktop: None,
                expected: "SW-K Studio · SW-K Pair",
                label: "server look + server dark palette",
            },
            Case {
                look: Err("swk-studio"),
                theme_id: "swk-pair@light",
                desktop: None,
                expected: "SW-K Studio · SW-K Pair · light",
                label: "server look + server light palette",
            },
            Case {
                look: Ok(ThemeLook::Pocket),
                theme_id: "swk-pair",
                desktop: None,
                expected: "Pocket · SW-K Pair",
                label: "built-in look + server palette",
            },
            Case {
                look: Ok(ThemeLook::Pocket),
                theme_id: "desktop",
                desktop: Some(custom_desktop_theme()),
                expected: "Pocket · Rose Pine",
                label: "built-in look + desktop palette",
            },
            Case {
                look: Err("swk-studio"),
                theme_id: "tokyo-night",
                desktop: None,
                expected: "SW-K Studio · Tokyo Night",
                label: "server look + built-in palette",
            },
            Case {
                look: Ok(ThemeLook::Lantern),
                theme_id: "tokyo-night",
                desktop: None,
                expected: "Lantern · Tokyo Night",
                label: "built-in Lantern look + built-in palette",
            },
        ];

        for case in &cases {
            let a11y_desc = rendered_tools_appearance_description(
                case.look,
                case.theme_id,
                case.desktop.clone(),
            );
            assert_eq!(
                a11y_desc, case.expected,
                "X-295 ({}): Tools Appearance a11y description must match active look and palette",
                case.label
            );
        }
    }
}

