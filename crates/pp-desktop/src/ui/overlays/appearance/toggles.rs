use pp_state::{
    ColumnWidth, Density, QuoteStyle, ThinkingMode,
};
use rune::{Color, Cursor, El, col, el, row, text};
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
                .px(10.0)
                .py(4.0)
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
                .child(text(desc).font(k.ty.small).color(t.muted).flow()),
        )
        .child(track);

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
        group = group.child(
            row()
                .px(10.0)
                .py(4.0)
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
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| on_press(st))
                .child(
                    text(opt_label)
                        .font(k.ty.small_medium)
                        .color(if active { t.text } else { t.muted }),
                ),
        );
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

    row()
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_toggle)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title).font(k.ty.ui_medium).color(t.text))
                .child(text(desc).font(k.ty.small).color(t.muted).wrap()),
        )
        .child(track)
}

