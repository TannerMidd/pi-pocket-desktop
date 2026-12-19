use pp_protocol::types::{
    ConversationId, DesignResolvedToken, DesignSystemData, DesignSystemResponse,
};
use pp_state::format_bytes;
use rune::{Align, Color, Cursor, El, ScrollSpec, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;
use crate::ui::tab_list::{TabNav, tab_list};
use crate::worker::BackendCommand;

use super::parse_hex_color;
use super::system_edit;
use super::widgets::{pill_badge, small_action_btn, token_color_hex, token_display_value};

pub(super) fn render_system_tab(
    s: &DesktopState,
    conv_id: ConversationId,
    system_resp: Option<&DesignSystemResponse>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut inner = col().w_full().min_w(0.0).padding(12.0).gap(12.0);

    if s.design.system_loading && system_resp.is_none() {
        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(36.0)
                .center()
                .gap(6.0)
                .child(icons::svg(&icons::PALETTE, 24.0, t.brand))
                .child(
                    text("Loading Design System…")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                ),
        );
    } else if let Some(err) = s.design.system_error.as_deref()
        && system_resp.is_none()
    {
        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(18.0)
                .center()
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.35))
                .child(
                    text("Could not load design system")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(
                    text(err)
                        .font(k.ty.small)
                        .color(t.muted)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(small_action_btn(
                    "design-sys-retry",
                    &icons::RELOAD,
                    "Retry",
                    false,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.design.system_loading = true;
                        st.design.system_error = None;
                        st.send_command(BackendCommand::LoadDesignSystem {
                            conv_id,
                            revision: None,
                        });
                    },
                )),
        );
    } else if let Some(sys) = system_resp.and_then(|r| r.system.as_ref()) {
        inner = render_populated_design_system(inner, s, conv_id, sys, k, t);
    } else {
        // No design system exists yet
        let legacy_bytes = system_resp.and_then(|r| r.legacy);
        let mut actions = row()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .flex_wrap()
            .center()
            .child(small_action_btn(
                "design-sys-create-prompt",
                &icons::SPARKLE,
                "Ask Pi to create Design System",
                true,
                k,
                t,
                |st: &mut DesktopState| {
                    st.insert_into_composer(
                        "Scan this project and make a design system for it with the design_system tool: the colors as a palette and as named roles (page, surface, text, muted, border, accent, and the statuses), light and dark modes, a type scale, spacing, corner radii, shadows, and motion, and component specimens for the main controls. Save it, then tell me what you found.".into(),
                    );
                    st.app.push_notice("info", "Added design system prompt to composer");
                },
            ));
        if let Some(sz) = legacy_bytes {
            actions = actions.child(small_action_btn(
                "design-sys-convert-legacy",
                &icons::BOOK,
                &format!(
                    "Convert .pi/design-system.md ({})",
                    format_bytes(sz as f64)
                ),
                false,
                k,
                t,
                |st: &mut DesktopState| {
                    st.insert_into_composer(
                        "This project has a design system in Markdown (.pi/design-system.md). Convert it into the structured design system with the design_system tool: the same colors, type, spacing, and rules, as tokens with named roles, light and dark modes, and component specimens. Keep every value, and tell me what you changed.".into(),
                    );
                    st.app.push_notice("info", "Added conversion prompt to composer");
                },
            ));
        }

        inner = inner.child(
            col()
                .key("design-system-empty")
                .w_full()
                .min_w(0.0)
                .padding(24.0)
                .center()
                .gap(10.0)
                .radius(t.r_card)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::PALETTE, 28.0, t.brand))
                .child(
                    text("No Design System yet")
                        .font(TextStyle::new(14.0, 620.0).lh(18.0))
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(
                    text("Create a structured `.pi/design/` token & component system so Pi designs and lint checks stay consistent across every artifact.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(actions),
        );
    }

    let scroll = col()
        .key("design-system-scroll")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(inner)
        .pocket_scroll_bar(k);
    let mut tab = col()
        .key("design-system-tab")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .child(scroll);
    if let Some(bar) = system_edit::save_bar(s, conv_id, k, t) {
        tab = tab.child(bar);
    }
    tab
}

fn render_populated_design_system(
    mut inner: El,
    s: &DesktopState,
    conv_id: ConversationId,
    sys: &DesignSystemData,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let active_mode = s
        .design
        .system_selected_mode
        .as_deref()
        .filter(|m| sys.modes.iter().any(|x| x == m))
        .or_else(|| sys.modes.first().map(String::as_str));
    let can_edit = s.design_system_can_edit();
    let edit_mode = active_mode.unwrap_or_default().to_string();

    let err_count = sys
        .problems
        .iter()
        .filter(|p| p.level.eq_ignore_ascii_case("error"))
        .count();
    let warn_count = sys
        .problems
        .iter()
        .filter(|p| p.level.eq_ignore_ascii_case("warning"))
        .count();

    // Summary header card
    let mut summary = col()
        .key("design-sys-summary")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .flex_wrap()
                .child(
                    text(if sys.name.is_empty() {
                        "Design System"
                    } else {
                        &sys.name
                    })
                    .font(TextStyle::new(14.0, 650.0).lh(18.0))
                    .color(t.text)
                    .truncate()
                    .fluid(),
                )
                .child(pill_badge(
                    format!("{} tokens", sys.tokens.len()),
                    t.muted,
                    t.well,
                    t.hair,
                    k,
                    t,
                ))
                .child(pill_badge(
                    format!("{} components", sys.components.len()),
                    t.muted,
                    t.well,
                    t.hair,
                    k,
                    t,
                ))
                .child(if err_count > 0 {
                    pill_badge(
                        format!("{err_count} errors"),
                        t.err,
                        t.err_soft,
                        t.err.alpha(0.35),
                        k,
                        t,
                    )
                } else if warn_count > 0 {
                    pill_badge(
                        format!("{warn_count} warnings"),
                        t.warn,
                        t.warn_soft,
                        t.warn.alpha(0.35),
                        k,
                        t,
                    )
                } else {
                    pill_badge("Healthy", t.ok, t.ok_soft, t.ok.alpha(0.35), k, t)
                }),
        );

    if let Some(desc) = sys.description.as_deref().filter(|d| !d.trim().is_empty()) {
        summary = summary.child(text(desc).font(k.ty.small).color(t.muted).w_full().flow());
    }

    if sys.modes.len() > 1 {
        let nav = TabNav::new(sys.modes.iter().map(|m| format!("design-sys-mode-{m}")));
        let mut tabs = row().gap(4.0).items_center().flex_wrap().min_w(0.0);
        for (index, mode) in sys.modes.iter().enumerate() {
            let is_on = active_mode == Some(mode.as_str());
            let m_owned = mode.clone();
            tabs = tabs.child(nav.tab(
                index,
                mode_tab(mode, is_on, k, t),
                mode.as_str(),
                is_on,
                k,
                move |st: &mut DesktopState| {
                    st.design.system_selected_mode = Some(m_owned.clone());
                },
            ));
        }
        summary = summary.child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .items_center()
                .flex_wrap()
                .child(text("Mode:").font(k.ty.small_medium).color(t.muted))
                .child(tab_list(tabs, "Mode")),
        );
    }

    if can_edit {
        let has_errors = err_count > 0;
        summary = summary.child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .flex_wrap()
                .child(system_edit::publish_docs_button(
                    s, conv_id, has_errors, k, t,
                ))
                .child(system_edit::export_code_button(
                    s, conv_id, has_errors, k, t,
                ))
                .child(system_edit::modes_button(
                    sys,
                    s.design.system_modes_open,
                    k,
                    t,
                )),
        );
    } else {
        summary = summary.child(system_edit::read_only_note(k, t));
    }

    inner = inner.child(summary);
    if let Some(exp) = s.design.last_system_export.as_ref() {
        let exp_path = exp.path.clone();
        let copy_body = row()
            .key("design-sys-copy-export-path")
            .min_w(24.0)
            .min_h(24.0)
            .px(7.0)
            .py(3.5)
            .gap(4.0)
            .items_center()
            .justify_center()
            .fluid()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .hit()
            .child(icons::svg(&icons::COPY, 12.0, t.muted).a11y_hidden())
            .child(text("Copy path").font(k.ty.small).color(t.text));
        let copy_btn = headless::Button::new(kit_focus_ring(copy_body, k))
            .label("Copy path")
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                tx.copy(exp_path.clone());
                st.app.push_notice("info", "Copied export path");
            })
            .build();
        inner = inner.child(
            row()
                .key("design-sys-last-export")
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .gap(8.0)
                .flex_wrap()
                .items_center()
                .radius(t.r_row)
                .fill(t.ok_soft)
                .border(1.0, t.ok.alpha(0.38))
                .child(icons::svg(&icons::CHECK, 13.5, t.ok).a11y_hidden())
                .child(
                    col()
                        .grow(1.0)
                        .fluid()
                        .gap(1.0)
                        .child(
                            text(format!(
                                "Saved {} ({})",
                                exp.name,
                                format_bytes(exp.size as f64)
                            ))
                            .font(k.ty.small_medium)
                            .color(t.text)
                            .flow(),
                        )
                        .child(
                            text(&exp.path)
                                .font(TextStyle::new(10.0, 480.0).mono().lh(13.0))
                                .color(t.muted)
                                .truncate()
                                .fluid(),
                        ),
                )
                .child(copy_btn),
        );
    }
    if can_edit && s.design.system_modes_open {
        inner = inner.child(system_edit::modes_panel(s, conv_id, sys, k, t));
    }

    // 1. Color Swatches Grid
    let color_tokens: Vec<&DesignResolvedToken> = sys
        .tokens
        .iter()
        .filter(|tok| {
            tok.token_type.eq_ignore_ascii_case("color")
                || token_color_hex(tok, active_mode).is_some()
        })
        .collect();

    if !color_tokens.is_empty() {
        let mut swatch_grid = row()
            .key("design-sys-swatches")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .flex_wrap();
        for tok in color_tokens.iter().take(48) {
            let edited = can_edit
                .then(|| system_edit::edited_hex(s, conv_id, tok, &edit_mode))
                .flatten();
            let hex_str = edited
                .as_deref()
                .or_else(|| token_color_hex(tok, active_mode))
                .unwrap_or("");
            let swatch_color = parse_hex_color(hex_str).unwrap_or(t.card_raised);
            let disp_val = if !hex_str.is_empty() {
                hex_str.to_string()
            } else {
                token_display_value(tok, active_mode)
            };

            swatch_grid = swatch_grid.child(
                col()
                    .key(format!("design-swatch-{}", tok.name))
                    .flex_basis(118.0)
                    .grow(1.0)
                    .max_w(160.0)
                    .fluid()
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .clip_rounded(t.r_row)
                    .child(
                        el().w_full()
                            .h(36.0)
                            .fill(swatch_color)
                            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair),
                    )
                    .child(
                        col()
                            .w_full()
                            .min_w(0.0)
                            .px(7.0)
                            .py(5.0)
                            .gap(1.5)
                            .child(
                                text(&tok.name)
                                    .font(TextStyle::new(10.5, 600.0).lh(13.0))
                                    .color(t.text)
                                    .truncate()
                                    .fluid(),
                            )
                            .child(if can_edit {
                                swatch_editor(s, conv_id, sys, tok, &edit_mode, k, t)
                            } else {
                                text(disp_val)
                                    .font(TextStyle::new(9.5, 500.0).mono().lh(12.0))
                                    .color(t.muted)
                                    .truncate()
                                    .fluid()
                            }),
                    ),
            );
        }

        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    text(format!("Color Swatches ({})", color_tokens.len()))
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(swatch_grid),
        );
    }

    // 2. Typography & Spacing / Dimension scales
    let scale_tokens: Vec<&DesignResolvedToken> = sys
        .tokens
        .iter()
        .filter(|tok| {
            !tok.token_type.eq_ignore_ascii_case("color")
                && token_color_hex(tok, active_mode).is_none()
        })
        .collect();

    if !scale_tokens.is_empty() {
        let mut scale_list = col()
            .key("design-sys-scales")
            .w_full()
            .min_w(0.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair);
        for tok in scale_tokens.iter().take(40) {
            let val = token_display_value(tok, active_mode);
            scale_list = scale_list.child(
                row()
                    .key(format!("design-scale-{}", tok.name))
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(6.0)
                    .gap(8.0)
                    .items_center()
                    .flex_wrap()
                    .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                    .child(
                        text(&tok.name)
                            .font(k.ty.small_medium)
                            .color(t.text)
                            .truncate()
                            .grow(1.0)
                            .fluid(),
                    )
                    .child(pill_badge(&tok.token_type, t.faint, t.well, t.hair, k, t))
                    .child(if can_edit {
                        scale_editor(s, conv_id, sys, tok, &edit_mode, k, t)
                    } else {
                        text(val)
                            .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                            .color(t.muted)
                            .truncate()
                            .fluid()
                            .max_w(140.0)
                    }),
            );
        }
        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    text(format!(
                        "Typography & Spacing Scales ({})",
                        scale_tokens.len()
                    ))
                    .font(k.ty.small_medium)
                    .color(t.muted),
                )
                .child(scale_list),
        );
    }

    // 3. Components & Rules
    if !sys.components.is_empty() {
        let mut comp_col = col()
            .key("design-sys-components")
            .w_full()
            .min_w(0.0)
            .gap(6.0);
        for comp in &sys.components {
            let mut states_row = row().w_full().min_w(0.0).gap(4.0).flex_wrap();
            for st_name in &comp.states {
                states_row = states_row.child(pill_badge(st_name, t.muted, t.well, t.hair, k, t));
            }
            comp_col = comp_col.child(
                col()
                    .key(format!("design-comp-{}", comp.slug))
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .gap(4.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        row()
                            .w_full()
                            .min_w(0.0)
                            .gap(6.0)
                            .flex_wrap()
                            .items_center()
                            .child(
                                text(&comp.name)
                                    .font(k.ty.small_medium)
                                    .color(t.text)
                                    .truncate()
                                    .fluid(),
                            )
                            .child(
                                text(&comp.slug)
                                    .font(k.ty.mono)
                                    .color(t.faint)
                                    .truncate()
                                    .fluid(),
                            ),
                    )
                    .child(
                        text(&comp.description)
                            .font(k.ty.small)
                            .color(t.muted)
                            .w_full()
                            .flow(),
                    )
                    .child(states_row),
            );
        }
        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    text(format!("Components ({})", sys.components.len()))
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(comp_col),
        );
    }

    // 4. Guidelines: the editor, or a preview for a viewer
    if can_edit {
        inner = inner.child(system_edit::guidelines_editor(s, conv_id, sys, k, t));
    } else if !sys.guidelines.trim().is_empty() {
        let excerpt: String = sys.guidelines.trim().chars().take(1200).collect();
        inner = inner.child(
            col()
                .key("design-sys-guidelines")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    text("Guidelines & Rules")
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .padding(10.0)
                        .radius(t.r_card)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .child(text(excerpt).font(k.ty.small).color(t.body).w_full().flow()),
                ),
        );
    }

    // 5. Problems / Notes
    if !sys.problems.is_empty() {
        let mut prob_col = col().w_full().min_w(0.0).gap(5.0);
        for (idx, p) in sys.problems.iter().enumerate() {
            let is_err = p.level.eq_ignore_ascii_case("error");
            let (fg, bg) = if is_err {
                (t.err, t.err_soft)
            } else {
                (t.warn, t.warn_soft)
            };
            prob_col = prob_col.child(
                row()
                    .key(format!("design-sys-prob-{idx}"))
                    .w_full()
                    .min_w(0.0)
                    .padding(8.0)
                    .gap(8.0)
                    .items_start()
                    .radius(t.r_row)
                    .fill(bg)
                    .border(1.0, fg.alpha(0.35))
                    .child(pill_badge(
                        if is_err { "error" } else { "warning" },
                        fg,
                        t.card,
                        fg.alpha(0.35),
                        k,
                        t,
                    ))
                    .child(
                        col().grow(1.0).fluid().child(
                            text(&p.message)
                                .font(k.ty.small)
                                .color(t.text)
                                .w_full()
                                .flow(),
                        ),
                    ),
            );
        }
        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    text(format!("System Diagnostics ({})", sys.problems.len()))
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(prob_col),
        );
    }

    inner
}

/// The visual of 1 mode tab: the selected mode is filled with the accent.
fn mode_tab(mode: &str, active: bool, k: &Kit, t: &PocketTokens) -> El {
    el().key(format!("design-sys-mode-{mode}"))
        .h(24.0)
        .px(8.0)
        .center()
        .radius(t.r_control)
        .fill(if active {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if active {
                t.brand.alpha(0.45)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if active { t.brand_soft } else { t.card_raised })
        .child(
            text(mode)
                .font(if active {
                    k.ty.small_medium
                } else {
                    k.ty.small
                })
                .color(if active { t.brand } else { t.muted }),
        )
}

/// The value field of a swatch, with Use default in a mode that is not the default.
fn swatch_editor(
    s: &DesktopState,
    conv_id: ConversationId,
    sys: &DesignSystemData,
    tok: &DesignResolvedToken,
    mode: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut cell = col()
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .child(system_edit::value_field(s, conv_id, tok, mode, k));
    if let Some(reset) = system_edit::reset_button(conv_id, sys, tok, mode, k, t) {
        cell = cell.child(reset);
    }
    cell
}

/// The value field of a scale row, with Use default in a mode that is not the default.
fn scale_editor(
    s: &DesktopState,
    conv_id: ConversationId,
    sys: &DesignSystemData,
    tok: &DesignResolvedToken,
    mode: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut cell = row()
        .flex_basis(160.0)
        .grow(1.0)
        .max_w(260.0)
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(system_edit::value_field(s, conv_id, tok, mode, k)),
        );
    if let Some(reset) = system_edit::reset_button(conv_id, sys, tok, mode, k, t) {
        cell = cell.child(reset);
    }
    cell
}

#[cfg(test)]
mod t139_dump {
    //! P-226: a headless layout dump of the System tab (the shot pair of the brief): 1280x800
    //! with a 420 pt inspector. Run with `--nocapture`: each keyed element of the tab prints its
    //! key, rect, role, name, and Tab stop.

    use std::collections::HashMap;

    use pp_protocol::types::{
        DesignResolvedToken, DesignSystemData, DesignSystemResponse, DesignTokenModeValue,
    };
    use pp_state::InspectorTab;
    use rune::{Env, Runtime};
    use serde_json::json;

    use crate::app_state::{DesignTab, DesktopState};

    fn seeded() -> DesktopState {
        let mut s = DesktopState::new_with_demo(None, None, true);
        s.apply_scene("chat");
        let conv_id = s.app.active_session.unwrap_or(101);
        s.app.user.role = "owner".into();
        s.app.inspector = InspectorTab::Design;
        s.inspector_pane.set_width(420.0);
        s.design.tab = DesignTab::System;
        let value = |v: serde_json::Value| DesignTokenModeValue {
            css: v.as_str().unwrap_or("16px").to_string(),
            hex: v.as_str().map(str::to_string),
            value: v,
            ..Default::default()
        };
        let tok = |name: &str, ty: &str, light: serde_json::Value, dark: serde_json::Value| {
            let mut modes = HashMap::new();
            modes.insert("light".to_string(), value(light));
            modes.insert("dark".to_string(), value(dark));
            DesignResolvedToken {
                name: name.into(),
                token_type: ty.into(),
                modes,
                ..Default::default()
            }
        };
        s.design.system_by_room.insert(
            conv_id,
            DesignSystemResponse {
                system: Some(DesignSystemData {
                    name: "Pocket UI".into(),
                    modes: vec!["light".into(), "dark".into()],
                    tokens: vec![
                        tok("color.brand", "color", json!("#e85d3c"), json!("#f07a5c")),
                        tok("color.text", "color", json!("#1a1b26"), json!("#c0caf5")),
                        tok(
                            "space.md",
                            "dimension",
                            json!({ "value": 16, "unit": "px" }),
                            json!({ "value": 16, "unit": "px" }),
                        ),
                    ],
                    guidelines: "Keep it calm.".into(),
                    revision: "rev1".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        s
    }

    #[test]
    fn t139_dump_system_tab_layout() {
        let mut rt = Runtime::new(
            seeded(),
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        let all = rt.elements();
        let Some(root) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("design-system-scroll"))
        else {
            println!("T139-DUMP no design-system-scroll");
            return;
        };
        for (idx, e) in all.iter().enumerate() {
            if e.exiting || e.key.is_none() {
                continue;
            }
            let mut cur = Some(idx);
            let mut inside = false;
            while let Some(i) = cur {
                if i == root || all[i].key.as_deref() == Some("design-sys-savebar") {
                    inside = true;
                    break;
                }
                cur = all[i].parent;
            }
            if !inside {
                continue;
            }
            println!(
                "T139-DUMP key={:?} rect=[{:.0},{:.0},{:.0},{:.0}] role={:?} name={:?} \
                 focusable={}",
                e.key.as_deref().unwrap_or(""),
                e.rect[0],
                e.rect[1],
                e.rect[2],
                e.rect[3],
                e.role,
                e.accessible_name
                    .clone()
                    .or(e.label.clone())
                    .unwrap_or_default(),
                e.focusable
            );
        }
    }
}
