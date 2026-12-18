
use pp_state::InspectorTab;
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;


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

pub(crate) fn render_tool_row(
    key: &'static str,
    icon: &'static Icon,
    title: &str,
    subtitle: &str,
    trailing: ToolTrailing,
    t: &PocketTokens,
    on_click: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let toggle_state = match trailing {
        ToolTrailing::Toggle { active, .. } => Some(active),
        _ => None,
    };
    let is_active = toggle_state == Some(true);
    let icon_color = if is_active { t.brand } else { t.muted };
    let shortcut = match &trailing {
        ToolTrailing::Keycap(chord) => Some(chord.clone()),
        _ => None,
    };

    let mut r = row()
        .key(key)
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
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
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.5)
                .child(
                    text(title)
                        .font(TextStyle::new(12.5, 540.0).lh(16.0))
                        .color(t.text)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.0, 420.0).lh(14.5))
                        .color(t.muted)
                        .truncate()
                        .shrink()
                        .min_w(0.0)
                        .a11y_hidden(),
                ),
        );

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
                    .radius(5.0)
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
                        .child(el().size(5.5, 5.5).radius(t.r_pill).fill(t.brand))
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
        .description(subtitle)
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

pub(super) fn render_tools_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let pal = s.app.active_palette();
    let header = row()
        .key("sidebar-tools-header")
        .w_full()
        .px(12.0)
        .pt(12.0)
        .pb(10.0)
        .items_center()
        .child(
            text("Tools")
                .font(TextStyle::new(15.5, 650.0).lh(20.0).tracking(-0.15))
                .color(t.text),
        );

    let ext_count = s
        .app
        .extensions
        .as_ref()
        .map_or(s.app.server_meta.extensions.len(), |e| e.modules.len());

    let body_inner = col()
        .w_full()
        .px(6.0)
        .py(6.0)
        .gap(1.0)
        .child(render_sidebar_section_label("WORKSPACE", false, t))
        .child(render_tool_row(
            "tool-launcher",
            &icons::COMMAND,
            "Command Palette",
            "Jump to sessions, actions & themes",
            ToolTrailing::Keycap(icons::mod_chord("K")),
            t,
            |st: &mut DesktopState| st.open_launcher(""),
        ))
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
        .child(render_tool_row(
            "tool-memory",
            &icons::BOOK,
            "Memory & Lessons",
            "Project, global & session lessons",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("memory"),
        ))
        .child(render_tool_row(
            "tool-schedules",
            &icons::CLOCK,
            "Schedules & Automations",
            "Recurring prompts & timed checks",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("schedules"),
        ))
        .child(render_tool_row(
            "tool-background",
            &icons::TERMINAL,
            "Background Jobs",
            "Live command logs & supervision",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("background"),
        ))
        .child(render_tool_row(
            "tool-artifacts",
            &icons::ARTIFACT,
            "All Artifacts",
            "Cross-session HTML, SVG & Markdown outputs",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("artifacts"),
        ))
        .child(render_tool_row(
            "tool-hooks",
            &icons::WEBHOOK,
            "Hooks & Repo Watches",
            "Webhooks & GitHub repository triggers",
            ToolTrailing::None,
            t,
            |st: &mut DesktopState| st.run_named_action("hooks"),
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
            &format!("{} · {}", s.app.look.label(), pal.name),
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
        .child(render_sidebar_section_label("INSPECTORS", true, t))
        .child(render_tool_row(
            "tool-files",
            &icons::FILE,
            "Files",
            "Browse workspace files",
            ToolTrailing::Toggle {
                active: s.app.inspector == InspectorTab::Files,
                active_label: "On",
            },
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-files"),
        ))
        .child(render_tool_row(
            "tool-changes",
            &icons::DIFF,
            "Changes & Diff",
            "Inspect modified files and patches",
            ToolTrailing::Toggle {
                active: s.app.inspector == InspectorTab::Changes,
                active_label: "On",
            },
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-changes"),
        ))
        .child(render_tool_row(
            "tool-peeks",
            &icons::PIP,
            "Live Peeks",
            "Monitor background rooms live",
            ToolTrailing::Toggle {
                active: s.app.inspector == InspectorTab::Peeks,
                active_label: "On",
            },
            t,
            |st: &mut DesktopState| st.run_named_action("toggle-peeks"),
        ))
        .child(render_sidebar_section_label("LAYOUT", true, t))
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
        ));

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
        .child(header)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(body)
}

