use pp_state::{
    CodeLigaturesPref, ColumnWidth, Density, FoldedLessons, MotionPref, PipMode, QuoteStyle,
    ThinkingMode, ToolCallsPref,
};
use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::ui::sheets_settings::widgets::{kit_focus_ring_inset, sheet_button, sheet_toggle};

pub(super) fn render_layout_controls(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Vec<El> {
    let mut rows = Vec::new();

    rows.push(text_size_row(s, k, t));

    rows.push(keyed_segmented_setting_row(
        "appearance-column-width",
        "Column Width",
        None,
        k,
        t,
        ColumnWidth::ALL.iter().copied().map(|w| {
            let active = s.app.column_width == w;
            let key = match w {
                ColumnWidth::Comfortable => "appearance-column-width-comfortable",
                ColumnWidth::Wide => "appearance-column-width-wide",
                ColumnWidth::Full => "appearance-column-width-full",
            };
            (
                key,
                w.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.column_width = w;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    ));

    rows.push(keyed_segmented_setting_row(
        "appearance-switch-sessions",
        "Switch sessions with",
        Some("Tabs shows the first 9 sessions above the chat and folds the sidebar"),
        k,
        t,
        [
            (
                "appearance-switch-sidebar",
                "Sidebar",
                !s.app.show_session_tabs,
                Box::new(|st: &mut DesktopState| {
                    if st.app.show_session_tabs {
                        st.app.show_session_tabs = false;
                        st.app.sidebar_folded = false;
                        st.save_prefs();
                    }
                }) as Box<dyn Fn(&mut DesktopState)>,
            ),
            (
                "appearance-switch-tabs",
                "Tabs",
                s.app.show_session_tabs,
                Box::new(|st: &mut DesktopState| {
                    if !st.app.show_session_tabs {
                        st.app.show_session_tabs = true;
                        st.app.sidebar_folded = true;
                        st.save_prefs();
                    }
                }) as Box<dyn Fn(&mut DesktopState)>,
            ),
        ],
    ));

    // An older server has no workspaces.
    if s.app.workspaces_available() {
        let on = s.app.group_by_workspace;
        let choose = |by_workspace: bool| {
            Box::new(move |st: &mut DesktopState| {
                st.app.group_by_workspace = by_workspace;
                // The tab that shows it.
                st.app.sidebar_tab = pp_state::SidebarTab::Folders;
                st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                st.save_prefs();
            }) as Box<dyn Fn(&mut DesktopState)>
        };
        rows.push(keyed_segmented_setting_row(
            "appearance-group-sessions",
            "Group sessions by",
            Some(crate::ui::workspaces::WHAT),
            k,
            t,
            [
                ("appearance-group-folder", "Folder", !on, choose(false)),
                ("appearance-group-workspace", "Workspace", on, choose(true)),
            ],
        ));
    }

    rows.push(keyed_toggle_setting_row(
        "appearance-session-details",
        "Session details",
        "Show the folder and tags under each session title.",
        s.app.session_details,
        false,
        k,
        t,
        |st: &mut DesktopState| {
            st.app.session_details = !st.app.session_details;
            st.save_prefs();
        },
    ));

    rows.push(keyed_segmented_setting_row(
        "appearance-motion",
        "Motion",
        Some("Auto follows your system setting; Fluid adds spring motion"),
        k,
        t,
        MotionPref::ALL.iter().copied().map(|mode| {
            let active = s.app.motion == mode;
            let key = match mode {
                MotionPref::Auto => "appearance-motion-auto",
                MotionPref::Full => "appearance-motion-full",
                MotionPref::Fluid => "appearance-motion-fluid",
                MotionPref::Reduced => "appearance-motion-reduced",
            };
            (
                key,
                mode.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.motion = mode;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    ));

    // Remaining real layout controls stay reachable below the principal rows.
    rows.push(keyed_segmented_setting_row(
        "appearance-density",
        "Density",
        Some("Spacing scale for lists and conversation chrome"),
        k,
        t,
        Density::ALL.iter().copied().map(|d| {
            let active = s.app.density == d;
            let key = match d {
                Density::Comfortable => "appearance-density-comfortable",
                Density::Compact => "appearance-density-compact",
                Density::Tight => "appearance-density-tight",
            };
            (
                key,
                d.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.density = d;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    ));

    rows.push(keyed_toggle_setting_row(
        "appearance-tiling",
        "Tiled windows",
        "Wide screens: pane gaps and active border",
        s.app.tiling,
        false,
        k,
        t,
        |st: &mut DesktopState| {
            st.app.tiling = !st.app.tiling;
            st.save_prefs();
        },
    ));

    rows.push(keyed_toggle_setting_row(
        "appearance-peeks",
        "Peek tiles",
        "Active sessions beside this one (Alt+P)",
        s.peeks_enabled,
        false,
        k,
        t,
        |st: &mut DesktopState| {
            st.toggle_peeks();
        },
    ));

    if s.app.desktop_theme.as_ref().is_some_and(|dt| dt.wallpaper) {
        let disabled = !s.app.tiling || s.theme_id != "desktop";
        rows.push(keyed_toggle_setting_row(
            "appearance-wallpaper",
            "Desktop wallpaper",
            "Requires Tiled windows and Desktop colors",
            s.app.wallpaper,
            disabled,
            k,
            t,
            |st: &mut DesktopState| {
                st.app.wallpaper = !st.app.wallpaper;
                st.save_prefs();
            },
        ));
    }

    rows.push(keyed_segmented_setting_row(
        "appearance-sidebar-mode",
        "Sidebar",
        None,
        k,
        t,
        [
            (
                "appearance-sidebar-open",
                "Open",
                !s.app.sidebar_folded,
                Box::new(|st: &mut DesktopState| {
                    st.app.sidebar_folded = false;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            ),
            (
                "appearance-sidebar-folded",
                "Folded",
                s.app.sidebar_folded,
                Box::new(|st: &mut DesktopState| {
                    st.app.sidebar_folded = true;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            ),
        ],
    ));

    if s.app.server_meta.pip && server_feature_available(s, ServerFeature::AssistantMode) {
        rows.push(keyed_segmented_setting_row(
            "appearance-pip-mode",
            "PiP",
            Some("Corner window or full conversation view"),
            k,
            t,
            PipMode::ALL.iter().copied().map(|mode| {
                let active = s.app.pip_mode == mode;
                let key = match mode {
                    PipMode::Floating => "appearance-pip-floating",
                    PipMode::Board => "appearance-pip-board",
                };
                (
                    key,
                    mode.label(),
                    active,
                    Box::new(move |st: &mut DesktopState| {
                        st.set_pip_mode(mode);
                    }) as Box<dyn Fn(&mut DesktopState)>,
                )
            }),
        ));
    }

    rows.push(keyed_segmented_setting_row(
        "appearance-code-ligatures",
        "Code ligatures",
        Some("Joined glyphs in code (=>, !=). Theme follows the active theme; off by default"),
        k,
        t,
        CodeLigaturesPref::ALL.iter().copied().map(|mode| {
            let active = s.app.code_ligatures == mode;
            let key = match mode {
                CodeLigaturesPref::Theme => "appearance-code-ligatures-theme",
                CodeLigaturesPref::On => "appearance-code-ligatures-on",
                CodeLigaturesPref::Off => "appearance-code-ligatures-off",
            };
            (
                key,
                mode.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.code_ligatures = mode;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    ));

    rows
}

/// Conversation reading controls matching the web Appearance sheet
/// (`web/sheets/appearance.js:858-969`, P-055): Show thinking, Keep activity folded,
/// Lessons in folded activity (when Memory is enabled), and Wait for updates.
pub(super) fn render_conversation_controls(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Vec<El> {
    let mut rows = Vec::new();

    rows.push(keyed_segmented_setting_row(
        "appearance-thinking",
        "Thinking",
        None,
        k,
        t,
        ThinkingMode::ALL.iter().copied().map(|m| {
            let active = s.app.thinking_mode == m;
            let key = match m {
                ThinkingMode::Off => "appearance-thinking-off",
                ThinkingMode::Folded => "appearance-thinking-folded",
                ThinkingMode::Open => "appearance-thinking-open",
            };
            (
                key,
                m.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.thinking_mode = m;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    ));

    rows.push(keyed_segmented_setting_row(
        "appearance-tool-calls",
        "Tool calls",
        Some("How running and finished tool calls behave"),
        k,
        t,
        ToolCallsPref::ALL.iter().copied().map(|mode| {
            let active = s.app.tool_calls == mode;
            let key = match mode {
                ToolCallsPref::StayOpen => "appearance-tool-calls-stay-open",
                ToolCallsPref::FoldWhenFinished => "appearance-tool-calls-fold-when-finished",
                ToolCallsPref::OnlyWhenFinished => "appearance-tool-calls-only-when-finished",
            };
            (
                key,
                mode.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.tool_calls = mode;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    ));

    rows.push(keyed_toggle_setting_row(
        "appearance-fold-activity",
        "Keep activity folded",
        "Keep thinking and tool calls collapsed, even while running",
        s.app.fold_activity,
        false,
        k,
        t,
        |st: &mut DesktopState| {
            st.app.fold_activity = !st.app.fold_activity;
            st.save_prefs();
        },
    ));

    let memory_available = s
        .app
        .server_meta
        .extensions
        .iter()
        .any(|ext| ext.eq_ignore_ascii_case("pocket-memory"))
        || s.app
            .active_room()
            .is_some_and(|room| room.memory.is_some());

    if memory_available {
        rows.push(keyed_segmented_setting_row(
            "appearance-folded-lessons",
            "Lessons in folded activity",
            Some("Pending lessons: show Approve card or count badge"),
            k,
            t,
            FoldedLessons::ALL.iter().copied().map(|mode| {
                let active = s.app.folded_lessons == mode;
                let key = match mode {
                    FoldedLessons::Card => "appearance-folded-lessons-card",
                    FoldedLessons::Badge => "appearance-folded-lessons-badge",
                };
                (
                    key,
                    mode.label(),
                    active,
                    Box::new(move |st: &mut DesktopState| {
                        st.app.folded_lessons = mode;
                        st.save_prefs();
                    }) as Box<dyn Fn(&mut DesktopState)>,
                )
            }),
        ));
    }

    rows.push(keyed_toggle_setting_row(
        "appearance-wait-for-updates",
        "Wait for updates",
        "Wait for fresh updates before showing a session you return to",
        s.app.wait_for_updates,
        false,
        k,
        t,
        |st: &mut DesktopState| {
            st.app.wait_for_updates = !st.app.wait_for_updates;
            if !st.app.wait_for_updates {
                st.session_hold.holding = None;
            }
            st.save_prefs();
        },
    ));

    rows
}

/// Quote controls matching the web Appearance sheet (`web/sheets/appearance.js:917-959`, X-291):
/// Reply to a passage, Quotes in the message box (when Reply is on), and Ask PiP about a passage
/// (when PiP is available). All controls use the T-46 `sheet_toggle` helper.
pub(super) fn render_quote_controls(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Vec<El> {
    let mut rows = Vec::new();
    rows.push(keyed_toggle_setting_row(
        "appearance-quote-reply",
        "Reply to a passage",
        "Show a Reply button when selecting text in Pi's replies",
        s.app.quote_reply,
        false,
        k,
        t,
        |st: &mut DesktopState| {
            st.app.quote_reply = !st.app.quote_reply;
            st.save_prefs();
        },
    ));

    if s.app.quote_reply {
        let mut group = row()
            .padding(3.0)
            .gap(3.0)
            .radius(t.r_control)
            .fill(t.well)
            .border(1.0, t.hair);

        for &style in QuoteStyle::ALL {
            let active = s.app.quote_style == style;
            let pill = row()
                .key(format!("appearance-quote-style-{}", style.id()))
                .min_w(24.0)
                .min_h(36.0)
                .px(10.0)
                .py(4.0)
                .items_center()
                .justify_center()
                .radius(t.r_row)
                .fill(if active {
                    t.card_raised
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if active {
                        t.hair_strong
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover_fill(if active { t.card_raised } else { k.c.hover })
                .child(text(style.label()).font(k.ty.ui_medium).color(if active {
                    t.text
                } else {
                    t.muted
                }));
            group = group.child(sheet_toggle(
                pill,
                style.label(),
                None,
                active,
                k,
                move |st: &mut DesktopState| {
                    st.app.quote_style = style;
                    st.save_prefs();
                },
            ));
        }

        rows.push(
            row()
                .key("appearance-quote-style")
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(10.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text("Quotes in the message box")
                                .font(k.ty.body_medium)
                                .color(t.text)
                                .flow(),
                        )
                        .child(
                            text("Inline style or a separate strip above the box")
                                .font(k.ty.ui)
                                .color(t.muted)
                                .flow(),
                        ),
                )
                .child(group),
        );
    }

    if s.app.server_meta.pip && server_feature_available(s, ServerFeature::AssistantMode) {
        rows.push(keyed_toggle_setting_row(
            "appearance-ask-pip-quote",
            "Ask PiP about a passage",
            "Show a PiP button when selecting text in Pi's replies",
            s.app.ask_pip_quote,
            false,
            k,
            t,
            |st: &mut DesktopState| {
                st.app.ask_pip_quote = !st.app.ask_pip_quote;
                st.save_prefs();
            },
        ));
    }

    rows
}

#[allow(clippy::too_many_arguments)]
fn keyed_toggle_setting_row(
    key: &'static str,
    title: &'static str,
    desc: &'static str,
    on: bool,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let track = row()
        .w(36.0)
        .h(20.0)
        .px(2.0)
        .items_center()
        .justify_start()
        .radius(t.r_round)
        .fill(if on { t.brand_fill } else { t.well })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .child(
            crate::ui::motion::switch_thumb(el(), on)
                .radius(t.r_round)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        );

    let mut content = row()
        .key(key)
        .w_full()
        .min_w(0.0)
        .min_h(56.0)
        .px(16.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .fill(Color::TRANSPARENT)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(title)
                        .font(k.ty.body_medium)
                        .color(if disabled { t.muted } else { t.text })
                        .flow(),
                )
                .child(text(desc).font(k.ty.ui).color(t.muted).flow().a11y_hidden()),
        )
        .child(track.a11y_hidden());

    if !disabled {
        content = content.hover_fill(k.c.hover).press_fill(k.c.pressed);
    } else {
        content = content.opacity(0.6);
    }

    let content = kit_focus_ring_inset(
        if disabled {
            content.hit()
        } else {
            content.cursor(Cursor::Pointer).hit()
        },
        k,
    );
    headless::Toggle::new(on, content)
        .label(title)
        .description(desc)
        .disabled(disabled)
        .press_on_return(true)
        .on_toggle(on_toggle)
        .build()
}

fn keyed_segmented_setting_row<'a>(
    row_key: &'static str,
    title: &'static str,
    desc: Option<&'static str>,
    k: &Kit,
    t: &PocketTokens,
    options: impl IntoIterator<Item = (&'static str, &'a str, bool, Box<dyn Fn(&mut DesktopState)>)>,
) -> El {
    let mut group = row()
        .padding(3.0)
        .gap(3.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);

    for (opt_key, opt_label, active, on_press) in options {
        let pill = row()
            .key(opt_key)
            .min_w(24.0)
            .min_h(36.0)
            .px(10.0)
            .py(4.0)
            .items_center()
            .justify_center()
            .radius(t.r_row)
            .fill(if active {
                t.card_raised
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if active {
                    t.hair_strong
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active { t.card_raised } else { k.c.hover })
            .child(text(opt_label).font(k.ty.ui_medium).color(if active {
                t.text
            } else {
                t.muted
            }));
        group = group.child(sheet_toggle(
            pill,
            opt_label,
            None,
            active,
            k,
            move |st: &mut DesktopState| on_press(st),
        ));
    }

    let mut label_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(text(title).font(k.ty.body_medium).color(t.text).flow());
    if let Some(detail) = desc {
        label_col = label_col.child(text(detail).font(k.ty.ui).color(t.muted).flow());
    }

    row()
        .key(row_key)
        .w_full()
        .min_w(0.0)
        .min_h(56.0)
        .px(16.0)
        .py(10.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(12.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(label_col)
        .child(group)
}

pub(crate) fn apply_text_size(st: &mut DesktopState, value: f32) {
    let size = pp_state::conversation_text_size(value);
    if size != st.app.font_size {
        st.app.font_size = size;
        st.save_prefs();
    }
}

fn finish_text_size(st: &mut DesktopState) {
    if let Some(edit) = st.theme_ui.text_size_edit.take()
        && let Ok(size) = edit.text.trim().parse::<f32>()
        && size.is_finite()
    {
        apply_text_size(st, size);
    }
}

fn text_size_row(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    use pp_state::{DEFAULT_TEXT_SIZE, MAX_TEXT_SIZE, MIN_TEXT_SIZE, TEXT_SIZE_STEP};
    use rune::{TextEdit, Tx};
    let size = s.app.font_size;
    let current = TextEdit::new(size.to_string());
    let field = rune_kit::TextInput::new(s.theme_ui.text_size_edit.as_ref().unwrap_or(&current))
        .label("Conversation text size in pixels")
        .width(Some(64.0))
        .text_style(k.ty.ui.lh(24.0))
        .height(36.0)
        .on_edit(|st: &mut DesktopState| {
            st.theme_ui
                .text_size_edit
                .get_or_insert_with(|| TextEdit::new(st.app.font_size.to_string()))
        })
        .on_change(|st: &mut DesktopState, _: &mut Tx| {
            if let Some(edit) = &st.theme_ui.text_size_edit
                && let Ok(size) = edit.text.trim().parse::<f32>()
                && (MIN_TEXT_SIZE..=MAX_TEXT_SIZE).contains(&size)
            {
                apply_text_size(st, size);
            }
        })
        .on_submit(|st: &mut DesktopState, tx: &mut Tx| {
            finish_text_size(st);
            tx.blur();
        })
        .build(k)
        .key("appearance-font-input")
        .on_focus_within_change(|st: &mut DesktopState, within, _| {
            if !within {
                finish_text_size(st);
            }
        });
    let mut presets = row().min_w(0.0).flex_wrap().gap(4.0);
    for (key, label, px) in [
        ("appearance-font-13", "13", 13.0),
        ("appearance-font-15", "15", 15.0),
        ("appearance-font-17", "17", 17.0),
        ("appearance-font-20", "20", 20.0),
    ] {
        let active = px == size;
        let button = row()
            .key(key)
            .size(36.0, 36.0)
            .center()
            .radius(t.r_control)
            .fill(if active { t.brand_fill } else { t.card })
            .border(1.0, if active { t.brand_fill } else { t.hair_strong })
            .hover_fill(if active { t.brand_fill } else { k.c.hover })
            .child(text(label).font(k.ty.ui_medium).color(if active {
                t.brand_fill_ink
            } else {
                t.text
            }));
        presets = presets.child(sheet_toggle(
            button,
            format!("{label} pixels"),
            None,
            active,
            k,
            move |st| {
                st.theme_ui.text_size_edit = None;
                apply_text_size(st, px);
            },
        ));
    }
    let controls = row()
        .items_center()
        .gap(4.0)
        .min_w(0.0)
        .flex_wrap()
        .child(appearance_small_button(
            "appearance-font-dec",
            "−",
            "Decrease font size",
            36.0,
            k,
            t,
            |st| {
                apply_text_size(st, st.app.font_size - TEXT_SIZE_STEP);
            },
        ))
        .child(field)
        .child(text("px").font(k.ty.ui).color(t.muted))
        .child(appearance_small_button(
            "appearance-font-inc",
            "+",
            "Increase font size",
            36.0,
            k,
            t,
            |st| {
                apply_text_size(st, st.app.font_size + TEXT_SIZE_STEP);
            },
        ))
        .child(appearance_small_button(
            "appearance-font-reset",
            "Reset",
            "Reset font size",
            36.0,
            k,
            t,
            |st| {
                apply_text_size(st, DEFAULT_TEXT_SIZE);
            },
        ));
    col()
        .key("appearance-font-size-row")
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(10.0)
        .gap(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            text("Font Size")
                .font(k.ty.body_medium)
                .color(t.text)
                .flow(),
        )
        .child(
            text("Conversation only · 10–32 px in half-pixel steps")
                .font(k.ty.ui)
                .color(t.muted)
                .flow(),
        )
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .flex_wrap()
                .gap(8.0)
                .child(presets)
                .child(controls),
        )
}

fn appearance_small_button(
    key: &'static str,
    label: &'static str,
    description: &'static str,
    min_w: f32,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .min_w(min_w)
        .min_h(36.0)
        .px(10.0)
        .py(4.0)
        .center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .motion(crate::ui::motion::control())
        .help(description)
        .child(text(label).font(k.ty.ui_medium).color(t.text));
    sheet_button(body, label, false, k, on_press)
}

#[cfg(test)]
mod a11y19_tests {
    use pp_state::{ActiveModal, ConnectionStatus, QuoteStyle};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;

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
                    && ((*offset - 2.0).abs() < 0.05 || (*offset + 2.0).abs() < 0.05)
                    && color_close(*color, ring_color)
            )
        })
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64, ring_color: Color) {
        let mut reached = false;
        for _ in 0..80 {
            press_key(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-309: Tab must reach `{target}`; last focused = {:?}",
            rt.presented_focus_key()
        );
        *clock += 0.25;
        assert!(
            has_kit_focus_ring(rt, *clock, ring_color),
            "X-309: focused `{target}` must paint the kit focus ring"
        );
    }

    #[test]
    fn conversation_size_field_steps_presets_and_blur() {
        for width in [260.0, 720.0] {
            let st = DesktopState::new_with_demo(None, None, true);
            let mut rt = Runtime::new(
                st,
                |s, _| {
                    let k = build_kit_cached_for_state(s);
                    super::text_size_row(s, &k, &k.ext::<crate::theme_kit::PocketTokens>())
                },
                (width, 420.0),
                Env::new(true, 1.0),
            );
            let mut clock = 0.0;
            rt.frame(clock);
            assert_no_horizontal_overflow(&rt, "appearance-font-size-row", "text size editor");
            for (key, px) in [
                ("appearance-font-13", 13.0),
                ("appearance-font-inc", 13.5),
                ("appearance-font-dec", 13.0),
                ("appearance-font-17", 17.0),
                ("appearance-font-20", 20.0),
                ("appearance-font-reset", 15.0),
            ] {
                rt.click(key);
                clock += 0.25;
                rt.frame(clock);
                assert_eq!(rt.state.app.font_size, px, "{key} at {width}");
            }
            for (raw, expected) in [("4", 10.0), ("15.5", 15.5), ("44", 32.0)] {
                rt.click("appearance-font-input");
                clock += 0.25;
                rt.frame(clock);
                rt.key(KeyEvent {
                    key: Key::Command('a'),
                    mods: Mods::CMD,
                });
                press_key(&mut rt, Key::Text(raw.into()), &mut clock);
                if raw == "15.5" {
                    assert_eq!(rt.state.app.font_size, expected);
                }
                press_key(
                    &mut rt,
                    if raw == "44" { Key::Tab } else { Key::Enter },
                    &mut clock,
                );
                assert_eq!(rt.state.app.font_size, expected, "{raw} at {width}");
                assert!(rt.state.theme_ui.text_size_edit.is_none());
            }
        }
    }

    #[test]
    fn a11y19_x309_appearance_quote_controls_pass_audit() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.server_meta.pip = true;
        st.app.quote_reply = true;
        st.app.quote_style = QuoteStyle::Fade;
        st.app.active_modal = Some(ActiveModal::Appearance);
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

        assert_no_horizontal_overflow(&rt, "settings-workspace-panel", "X-309 appearance modal");

        let controls = [
            ("appearance-quote-reply", "Reply to a passage"),
            ("appearance-ask-pip-quote", "Ask PiP about a passage"),
            ("appearance-quote-style-fade", "Fade"),
            ("appearance-quote-style-tint", "Tint"),
            ("appearance-quote-style-ghost", "Ghost"),
            ("appearance-quote-style-separate", "Separate"),
        ];
        for (key, prefix) in controls {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("X-309: missing `{key}`"));
            assert_eq!(el.role, "button", "X-309: `{key}` must expose role button");
            assert!(el.focusable, "X-309: `{key}` must be a Tab stop");
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "X-309: `{key}` hit target must be >= 24x24 pt, got {}x{}",
                el.target[2],
                el.target[3]
            );
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert!(
                name.starts_with(prefix),
                "X-309: `{key}` name {name:?} must start with {prefix:?}"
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
                "X-309: `{key}` must have zero a11y audit issues, got {bad:#?}"
            );
        }

        // Keyboard activation: Space on Separate selects QuoteStyle::Separate; Return on Ask PiP toggles it.
        tab_to(
            &mut rt,
            "appearance-quote-style-separate",
            &mut clock,
            ring_color,
        );
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.quote_style,
            QuoteStyle::Separate,
            "X-309: Space on `appearance-quote-style-separate` must select Separate"
        );

        let before_pip = rt.state.app.ask_pip_quote;
        tab_to(&mut rt, "appearance-ask-pip-quote", &mut clock, ring_color);
        press_key(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.ask_pip_quote, !before_pip,
            "X-309: Return on `appearance-ask-pip-quote` must toggle ask_pip_quote"
        );
    }

    #[test]
    fn par6_p054_p055_appearance_controls_audit_and_interactions() {
        use pp_state::{FoldedLessons, MotionPref, ToolCallsPref};

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.server_meta.extensions = vec!["pocket-memory".into()];
        st.theme_id = "desktop".into();
        st.app.desktop_theme = Some(pp_protocol::types::DesktopTheme {
            name: "Omarchy".into(),
            colors: std::collections::HashMap::new(),
            wallpaper: true,
            stamp: "s1".into(),
        });
        st.app.active_modal = Some(ActiveModal::Appearance);

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..3 {
            clock += 0.25;
            rt.frame(clock);
        }

        assert_no_horizontal_overflow(&rt, "settings-workspace-panel", "PAR-6 appearance modal");
        assert_no_horizontal_overflow(&rt, "settings-workspace-scroll", "PAR-6 appearance scroll");

        let controls = [
            ("appearance-tiling", "Tiled windows"),
            ("appearance-peeks", "Peek tiles"),
            ("appearance-wallpaper", "Desktop wallpaper"),
            ("appearance-switch-sidebar", "Sidebar"),
            ("appearance-switch-tabs", "Tabs"),
            ("appearance-sidebar-open", "Open"),
            ("appearance-sidebar-folded", "Folded"),
            ("appearance-motion-auto", "Auto"),
            ("appearance-motion-full", "Full"),
            ("appearance-motion-reduced", "Reduced"),
            ("appearance-fold-activity", "Keep activity folded"),
            ("appearance-folded-lessons-card", "Card"),
            ("appearance-folded-lessons-badge", "Badge"),
            ("appearance-wait-for-updates", "Wait for updates"),
        ];
        for (key, prefix) in controls {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("PAR-6: missing `{key}`"));
            assert_eq!(el.role, "button", "PAR-6: `{key}` must expose role button");
            assert!(el.focusable, "PAR-6: `{key}` must be focusable");
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "PAR-6: `{key}` hit target must be >= 24x24 pt, got {}x{}",
                el.target[2],
                el.target[3]
            );
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert!(
                name.starts_with(prefix),
                "PAR-6: `{key}` name {name:?} must start with {prefix:?}"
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
                "PAR-6: `{key}` must have zero a11y audit issues, got {bad:#?}"
            );
        }

        // Scroll inside appearance-scroll and verify click interactions persist to LocalPrefs.
        let scroll_to = |rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64| {
            let scroller = crate::text_flow::check::rect_of(rt, "settings-workspace-scroll");
            let cx = scroller[0] + scroller[2] * 0.5;
            let cy = scroller[1] + scroller[3] * 0.5;
            for _ in 0..40 {
                let target = crate::text_flow::check::rect_of(rt, key);
                if target[1] >= scroller[1] + 4.0
                    && target[1] + target[3] <= scroller[1] + scroller[3] - 4.0
                {
                    break;
                }
                let dy = if target[1] < scroller[1] + 4.0 {
                    180.0
                } else {
                    -180.0
                };
                rt.wheel(cx, cy, dy);
                *clock += 0.25;
                rt.frame(*clock);
            }
        };

        scroll_to(&mut rt, "appearance-wallpaper", &mut clock);
        rt.click("appearance-wallpaper");
        clock += 0.25;
        rt.frame(clock);
        assert!(
            rt.state.app.wallpaper,
            "wallpaper toggles on when tiled + desktop"
        );

        scroll_to(&mut rt, "appearance-tiling", &mut clock);
        rt.click("appearance-tiling");
        clock += 0.25;
        rt.frame(clock);
        assert!(!rt.state.app.tiling, "tiling toggles off");

        // Disabled wallpaper toggle ignores clicks when tiling is off.
        scroll_to(&mut rt, "appearance-wallpaper", &mut clock);
        rt.click("appearance-wallpaper");
        clock += 0.25;
        rt.frame(clock);
        assert!(
            rt.state.app.wallpaper,
            "wallpaper toggle must be disabled when tiling is off"
        );

        scroll_to(&mut rt, "appearance-peeks", &mut clock);
        rt.click("appearance-peeks");
        clock += 0.25;
        rt.frame(clock);
        assert!(rt.state.peeks_enabled);

        scroll_to(&mut rt, "appearance-switch-tabs", &mut clock);
        rt.click("appearance-switch-tabs");
        clock += 0.25;
        rt.frame(clock);
        assert!(rt.state.app.show_session_tabs);
        assert!(rt.state.app.sidebar_folded);

        scroll_to(&mut rt, "appearance-sidebar-open", &mut clock);
        rt.click("appearance-sidebar-open");
        clock += 0.25;
        rt.frame(clock);
        assert!(!rt.state.app.sidebar_folded);

        scroll_to(&mut rt, "appearance-motion-reduced", &mut clock);
        rt.click("appearance-motion-reduced");
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(rt.state.app.motion, MotionPref::Reduced);

        assert_eq!(rt.state.app.tool_calls, ToolCallsPref::StayOpen);
        scroll_to(
            &mut rt,
            "appearance-tool-calls-only-when-finished",
            &mut clock,
        );
        rt.click("appearance-tool-calls-only-when-finished");
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(rt.state.app.tool_calls, ToolCallsPref::OnlyWhenFinished);

        scroll_to(
            &mut rt,
            "appearance-tool-calls-fold-when-finished",
            &mut clock,
        );
        rt.click("appearance-tool-calls-fold-when-finished");
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(rt.state.app.tool_calls, ToolCallsPref::FoldWhenFinished);

        scroll_to(&mut rt, "appearance-folded-lessons-badge", &mut clock);
        rt.click("appearance-folded-lessons-badge");
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(rt.state.app.folded_lessons, FoldedLessons::Badge);

        scroll_to(&mut rt, "appearance-wait-for-updates", &mut clock);
        rt.click("appearance-wait-for-updates");
        clock += 0.25;
        rt.frame(clock);
        assert!(rt.state.app.wait_for_updates);

        let saved = rt.state.to_local_prefs();
        assert!(!saved.tiling);
        assert!(saved.wallpaper);
        assert!(saved.show_session_tabs);
        assert!(!saved.sidebar_folded);
        assert_eq!(saved.motion, MotionPref::Reduced);
        assert_eq!(saved.tool_calls, ToolCallsPref::FoldWhenFinished);
        assert_eq!(saved.folded_lessons, FoldedLessons::Badge);
        assert!(saved.wait_for_updates);
    }

    #[test]
    fn alpha7_appearance_pip_fluid_ligatures_and_composer_editor_audit_and_interactions() {
        use pp_state::{CodeLigaturesPref, MotionPref, PipMode};

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.server_meta.pip = true;
        st.app.active_modal = Some(ActiveModal::Appearance);

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..3 {
            clock += 0.25;
            rt.frame(clock);
        }

        assert_no_horizontal_overflow(&rt, "settings-workspace-scroll", "alpha7 appearance scroll");

        let controls = [
            ("appearance-pip-floating", "Floating"),
            ("appearance-pip-board", "Board"),
            ("appearance-motion-fluid", "Fluid"),
            ("appearance-code-ligatures-theme", "Theme"),
            ("appearance-code-ligatures-on", "On"),
            ("appearance-code-ligatures-off", "Off"),
            ("appearance-composer-up-core-plan", "Move Plan earlier"),
            ("appearance-composer-down-core-plan", "Move Plan later"),
            (
                "appearance-composer-toggle-core-plan",
                "Plan in the message box",
            ),
        ];
        for (key, prefix) in controls {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("alpha7: missing `{key}`"));
            assert_eq!(el.role, "button", "alpha7: `{key}` must expose role button");
            assert!(el.focusable, "alpha7: `{key}` must be focusable");
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "alpha7: `{key}` hit target must be >= 24x24 pt, got {}x{}",
                el.target[2],
                el.target[3]
            );
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert!(
                name.starts_with(prefix),
                "alpha7: `{key}` name {name:?} must start with {prefix:?}"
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
                                | A11yAuditRule::DuplicateSiblingName
                        )
                })
                .map(|i| format!("{i:?}"))
                .collect();
            assert!(
                bad.is_empty(),
                "alpha7: `{key}` must have zero a11y audit issues, got {bad:#?}"
            );
        }

        // Fixed item `core:model` must be listed without move arrows or hide toggle.
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting
                    && e.key.as_deref() == Some("appearance-composer-row-core-model"))
        );
        assert!(!rt.elements().iter().any(
            |e| !e.exiting && e.key.as_deref() == Some("appearance-composer-toggle-core-model")
        ));
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("appearance-composer-reset")),
            "Reset button must stay hidden before any composer customization"
        );

        let scroll_to = |rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64| {
            let scroller = crate::text_flow::check::rect_of(rt, "settings-workspace-scroll");
            let cx = scroller[0] + scroller[2] * 0.5;
            let cy = scroller[1] + scroller[3] * 0.5;
            for _ in 0..50 {
                let target = crate::text_flow::check::rect_of(rt, key);
                if target[1] >= scroller[1] + 4.0
                    && target[1] + target[3] <= scroller[1] + scroller[3] - 4.0
                {
                    break;
                }
                let dy = if target[1] < scroller[1] + 4.0 {
                    180.0
                } else {
                    -180.0
                };
                rt.wheel(cx, cy, dy);
                *clock += 0.25;
                rt.frame(*clock);
            }
        };

        // 1. Toggle PiP mode to Board.
        scroll_to(&mut rt, "appearance-pip-board", &mut clock);
        rt.click("appearance-pip-board");
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(rt.state.app.pip_mode, PipMode::Board);

        // 2. Toggle Motion to Fluid.
        scroll_to(&mut rt, "appearance-motion-fluid", &mut clock);
        rt.click("appearance-motion-fluid");
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(rt.state.app.motion, MotionPref::Fluid);

        // 3. Toggle Code ligatures to On.
        scroll_to(&mut rt, "appearance-code-ligatures-on", &mut clock);
        rt.click("appearance-code-ligatures-on");
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(rt.state.app.code_ligatures, CodeLigaturesPref::On);

        // 4. Reorder & hide composer buttons, verify Reset appears and works.
        scroll_to(&mut rt, "appearance-composer-up-core-plan", &mut clock);
        rt.click("appearance-composer-up-core-plan");
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            rt.state.app.composer_order.first().map(String::as_str),
            Some("core:plan"),
            "moving Plan earlier must place it before Attach files"
        );

        scroll_to(
            &mut rt,
            "appearance-composer-toggle-core-history",
            &mut clock,
        );
        rt.click("appearance-composer-toggle-core-history");
        clock += 0.25;
        rt.frame(clock);
        assert!(rt.state.app.composer_hidden.contains("core:history"));

        let saved = rt.state.to_local_prefs();
        assert_eq!(saved.pip_mode, PipMode::Board);
        assert_eq!(saved.motion, MotionPref::Fluid);
        assert_eq!(saved.code_ligatures, CodeLigaturesPref::On);
        assert_eq!(
            saved.composer_order.first().map(String::as_str),
            Some("core:plan")
        );
        assert!(saved.composer_hidden.contains("core:history"));

        // Reset restores default composer order & visibility.
        scroll_to(&mut rt, "appearance-composer-reset", &mut clock);
        rt.click("appearance-composer-reset");
        clock += 0.25;
        rt.frame(clock);
        assert!(rt.state.app.composer_order.is_empty());
        assert!(rt.state.app.composer_hidden.is_empty());
    }
}
