use pp_state::{
    ColumnWidth, Density, QuoteStyle, ThinkingMode,
};
use rune::{Color, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::server_compat::{ServerFeature, server_feature_available};
use crate::ui::sheets_settings::widgets::sheet_toggle;

use super::super::widgets::secondary_button;

pub(super) fn render_layout_controls(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> (El, El, El, El, El, El) {
    // 3. Layout & Reading Controls (all persist prefs on change)
    let density_ctrl = segmented_row(
        "Density",
        k,
        t,
        Density::ALL.iter().copied().map(|d| {
            let active = s.app.density == d;
            (
                d.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.density = d;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    );

    let width_ctrl = segmented_row(
        "Column Width",
        k,
        t,
        ColumnWidth::ALL.iter().copied().map(|w| {
            let active = s.app.column_width == w;
            (
                w.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.column_width = w;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    );

    let thinking_ctrl = segmented_row(
        "Thinking",
        k,
        t,
        ThinkingMode::ALL.iter().copied().map(|m| {
            let active = s.app.thinking_mode == m;
            (
                m.label(),
                active,
                Box::new(move |st: &mut DesktopState| {
                    st.app.thinking_mode = m;
                    st.save_prefs();
                }) as Box<dyn Fn(&mut DesktopState)>,
            )
        }),
    );

    let font_size_row = row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(12.0)
        .child(text("Font Size").font(k.ty.ui_medium).color(t.text))
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(secondary_button("−", k, t, |st: &mut DesktopState| {
                    st.app.font_size = (st.app.font_size - 1.0).clamp(11.0, 20.0);
                    st.save_prefs();
                }))
                .child(
                    el().w(54.0)
                        .py(4.0)
                        .center()
                        .radius(t.r_control)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(
                            text(format!("{:.0}px", s.app.font_size))
                                .font(k.ty.mono)
                                .color(t.text),
                        ),
                )
                .child(secondary_button("+", k, t, |st: &mut DesktopState| {
                    st.app.font_size = (st.app.font_size + 1.0).clamp(11.0, 20.0);
                    st.save_prefs();
                }))
                .child(secondary_button("Reset", k, t, |st: &mut DesktopState| {
                    st.app.font_size = 14.0;
                    st.save_prefs();
                })),
        );

    let tabs_toggle = toggle_setting_row(
        "Session Tabs",
        "Show the open session tab strip across the top of the workspace",
        s.app.show_session_tabs,
        k,
        t,
        |st: &mut DesktopState| {
            st.app.show_session_tabs = !st.app.show_session_tabs;
            st.save_prefs();
        },
    );

    let fold_toggle = toggle_setting_row(
        "Fold Activity",
        "Group consecutive thinking and tool calls into compact collapsible rows",
        s.app.fold_activity,
        k,
        t,
        |st: &mut DesktopState| {
            st.app.fold_activity = !st.app.fold_activity;
            st.save_prefs();
        },
    );

    (density_ctrl, width_ctrl, thinking_ctrl, font_size_row, tabs_toggle, fold_toggle)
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
                .min_h(24.0)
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
                .child(
                    text(style.label())
                        .font(k.ty.small_medium)
                        .color(if active { t.text } else { t.muted }),
                );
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
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text("Quotes in the message box")
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .flow(),
                        )
                        .child(
                            text("Inline style or a separate strip above the box")
                                .font(k.ty.small)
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

fn keyed_toggle_setting_row(
    key: &'static str,
    title: &'static str,
    desc: &'static str,
    on: bool,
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
        .radius(t.r_pill)
        .fill(if on { t.brand_fill } else { t.well })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .child(if on { el().grow(1.0) } else { el() })
        .child(
            el().size(14.0, 14.0)
                .radius(t.r_pill)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        );

    let content = row()
        .key(key)
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(k.c.hover)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title).font(k.ty.ui_medium).color(t.text).flow())
                .child(text(desc).font(k.ty.small).color(t.muted).flow().a11y_hidden()),
        )
        .child(track.a11y_hidden());

    sheet_toggle(content, title, Some(desc), on, k, on_toggle)
}

fn segmented_row<'a>(
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    options: impl IntoIterator<Item = (&'a str, bool, Box<dyn Fn(&mut DesktopState)>)>,
) -> El {
    let mut group = row()
        .padding(3.0)
        .gap(3.0)
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);

    for (opt_label, active, on_press) in options {
        let pill = row()
            .min_w(24.0)
            .min_h(24.0)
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
            .child(
                text(opt_label)
                    .font(k.ty.small_medium)
                    .color(if active { t.text } else { t.muted }),
            );
        group = group.child(sheet_toggle(
            pill,
            opt_label,
            None,
            active,
            k,
            move |st: &mut DesktopState| on_press(st),
        ));
    }

    row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(12.0)
        .child(text(label).font(k.ty.ui_medium).color(t.text))
        .child(group)
}

fn toggle_setting_row(
    title: &str,
    desc: &str,
    on: bool,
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
        .radius(t.r_pill)
        .fill(if on { t.brand_fill } else { t.well })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .child(if on { el().grow(1.0) } else { el() })
        .child(
            el().size(14.0, 14.0)
                .radius(t.r_pill)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        );

    let content = row()
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(k.c.hover)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title).font(k.ty.ui_medium).color(t.text))
                .child(text(desc).font(k.ty.small).color(t.muted).wrap().a11y_hidden()),
        )
        .child(track.a11y_hidden());
    sheet_toggle(content, title, Some(desc), on, k, on_toggle)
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
                    && (*offset - 2.0).abs() < 0.05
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

        assert_no_horizontal_overflow(&rt, "appearance-modal", "X-309 appearance modal");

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
        tab_to(&mut rt, "appearance-quote-style-separate", &mut clock, ring_color);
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
}

