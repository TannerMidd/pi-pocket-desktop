use std::rc::Rc;

use pp_protocol::types::{
    ConversationId, DesignResolvedToken, DesignSystemData, DesignSystemResponse,
};
use pp_state::format_bytes;
use rune::{Align, Color, Cursor, El, GrowthSpec, ScrollSpec, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, kit_focus_ring_inset};
use crate::ui::tab_list::{TabNav, tab_list};
use crate::worker::BackendCommand;

use super::parse_hex_color;
use super::system_edit;
use super::widgets::{pill_badge, small_action_btn, token_color_hex, token_display_value};

const COMPARE_MODES: &str = crate::app_state::DesignStudioState::COMPARE_MODES;

fn token_matches(tok: &DesignResolvedToken, words: &[&str]) -> bool {
    if words.is_empty() {
        return true;
    }
    let mut fields = vec![
        tok.name.as_str(),
        tok.css_var.as_str(),
        tok.description.as_deref().unwrap_or_default(),
    ];
    for mode in tok.modes.values() {
        fields.push(&mode.css);
        fields.extend(mode.alias.as_deref());
        fields.extend(mode.hex.as_deref());
        fields.extend(mode.literal.as_deref());
        fields.extend(mode.value.as_str());
    }
    let text = fields.join(" ").to_lowercase();
    words.iter().all(|word| text.contains(word))
}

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
    let compare =
        sys.modes.len() > 1 && s.design.system_selected_mode.as_deref() == Some(COMPARE_MODES);
    let active_mode = s
        .design
        .system_selected_mode
        .as_deref()
        .filter(|m| sys.modes.iter().any(|x| x == m))
        .or_else(|| sys.modes.first().map(String::as_str));
    let can_edit = s.design_system_can_edit();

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
        let nav = TabNav::new(
            sys.modes
                .iter()
                .map(|m| format!("design-sys-mode-{m}"))
                .chain(std::iter::once("design-sys-compare-modes".to_string())),
        );
        let mut tabs = row().gap(4.0).items_center().flex_wrap().min_w(0.0);
        for (index, mode) in sys.modes.iter().enumerate() {
            let is_on = !compare && active_mode == Some(mode.as_str());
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
        let label = if sys.modes.len() == 2 { "Both" } else { "All" };
        tabs = tabs.child(nav.tab(
            sys.modes.len(),
            mode_tab(label, compare, k, t).key("design-sys-compare-modes"),
            label,
            compare,
            k,
            |st| st.design.system_selected_mode = Some(COMPARE_MODES.into()),
        ));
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

    let empty = rune::TextEdit::default();
    let search = s.design.system_search.get(&conv_id).unwrap_or(&empty);
    let query = search.text.trim().to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    if !sys.tokens.is_empty() || !sys.components.is_empty() || !query.is_empty() {
        let field = TextInput::new(search)
            .label("Find tokens and components")
            .placeholder("Find tokens and components…")
            .width(None)
            .on_edit(move |st: &mut DesktopState| {
                st.design.system_search.entry(conv_id).or_default()
            })
            .build(k)
            .key("design-sys-search");
        let mut bar = row()
            .key("design-sys-search-bar")
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(6.0)
            .child(el().grow(1.0).min_w(0.0).child(field));
        if !query.is_empty() {
            bar = bar.child(small_action_btn(
                "design-sys-search-clear",
                &icons::CLOSE,
                "Clear",
                false,
                k,
                t,
                move |st| {
                    st.design.system_search.remove(&conv_id);
                },
            ));
        }
        inner = inner.child(bar);
    }
    let mut swatches = Vec::new();
    let mut scales = Vec::new();
    for (i, tok) in sys.tokens.iter().enumerate() {
        if !token_matches(tok, &words) {
            continue;
        }
        if tok.token_type.eq_ignore_ascii_case("color")
            || token_color_hex(tok, active_mode).is_some()
            || (compare
                && sys
                    .modes
                    .iter()
                    .any(|m| token_color_hex(tok, Some(m)).is_some()))
        {
            swatches.push(i);
        } else {
            scales.push(i);
        }
    }
    let view = TokenView {
        s,
        conv_id,
        sys,
        active_mode,
        compare,
        k,
        t,
    };
    let components: Vec<_> = sys
        .components
        .iter()
        .filter(|comp| {
            query.is_empty()
                || format!("{} {} {}", comp.name, comp.description, comp.slug)
                    .to_lowercase()
                    .contains(&query)
        })
        .collect();
    if !query.is_empty() && swatches.is_empty() && scales.is_empty() && components.is_empty() {
        inner = inner.child(
            text("No matching tokens or components.")
                .key("design-sys-no-results")
                .font(k.ty.small)
                .color(t.muted)
                .w_full()
                .flow(),
        );
    }
    if !swatches.is_empty() {
        inner = inner.child(view.section(TokenKind::Swatch, swatches));
    }
    if !scales.is_empty() {
        inner = inner.child(view.section(TokenKind::Scale, scales));
    }

    // 3. Components & Rules
    if !components.is_empty() {
        let mut comp_col = col()
            .key("design-sys-components")
            .w_full()
            .min_w(0.0)
            .gap(6.0);
        for comp in &components {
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
                    .child(super::preview::component(
                        s,
                        conv_id,
                        comp,
                        active_mode,
                        k,
                        t,
                    ))
                    .children((!comp.tokens.is_empty()).then(|| {
                        text(format!("Tokens: {}", comp.tokens.join(", ")))
                            .key(format!("design-comp-tokens-{}", comp.slug))
                            .font(k.ty.small.mono())
                            .color(t.body)
                            .w_full()
                            .flow()
                    })),
            );
        }
        inner = inner.child(
            col()
                .key("design-sys-component-section")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    text(format!("Components ({})", components.len()))
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(comp_col),
        );
    }

    if can_edit {
        inner = inner.child(system_edit::guidelines_editor(s, conv_id, sys, k, t));
    } else if !sys.guidelines.trim().is_empty() {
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
                        .child(
                            text(sys.guidelines.trim())
                                .key("design-sys-guidelines-readonly")
                                .font(k.ty.small)
                                .color(t.body)
                                .w_full()
                                .flow(),
                        ),
                ),
        );
    }

    for (items, key, title) in [
        (&sys.problems, "prob", "System Diagnostics"),
        (&sys.notes, "note", "Notes"),
    ] {
        if items.is_empty() {
            continue;
        }
        let mut prob_col = col().w_full().min_w(0.0).gap(5.0);
        for (idx, p) in items.iter().enumerate() {
            let (label, fg, bg) = if p.level.eq_ignore_ascii_case("error") {
                ("error", t.err, t.err_soft)
            } else if p.level.eq_ignore_ascii_case("warning") || key == "prob" {
                ("warning", t.warn, t.warn_soft)
            } else {
                ("note", t.body, t.well)
            };
            let mut detail = col().grow(1.0).fluid().gap(4.0);
            for value in [p.file.as_deref(), p.token.as_deref()]
                .into_iter()
                .flatten()
            {
                detail = detail.child(
                    text(value)
                        .font(k.ty.small.mono())
                        .color(t.muted)
                        .w_full()
                        .flow(),
                );
            }
            detail = detail.child(
                text(&p.message)
                    .font(k.ty.small)
                    .color(t.text)
                    .w_full()
                    .flow(),
            );
            if let Some(fix) = p.fix.as_deref().filter(|v| !v.is_empty()) {
                detail = detail.child(
                    text(format!("Fix: {fix}"))
                        .font(k.ty.small)
                        .color(t.body)
                        .w_full()
                        .flow(),
                );
            }
            prob_col = prob_col.child(
                row()
                    .key(format!("design-sys-{key}-{idx}"))
                    .w_full()
                    .min_w(0.0)
                    .padding(8.0)
                    .gap(8.0)
                    .items_start()
                    .radius(t.r_row)
                    .fill(bg)
                    .border(1.0, fg.alpha(0.35))
                    .child(pill_badge(label, fg, t.card, fg.alpha(0.35), k, t))
                    .child(detail),
            );
        }
        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    text(format!("{title} ({})", items.len()))
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(prob_col),
        );
    }

    inner
}

#[derive(Clone, Copy)]
enum TokenKind {
    Swatch,
    Scale,
}

impl TokenKind {
    fn key(self, name: &str) -> String {
        match self {
            Self::Swatch => format!("design-swatch-{name}"),
            Self::Scale => format!("design-scale-{name}"),
        }
    }
}

#[derive(Clone, Copy)]
struct TokenView<'a> {
    s: &'a DesktopState,
    conv_id: ConversationId,
    sys: &'a DesignSystemData,
    active_mode: Option<&'a str>,
    compare: bool,
    k: &'a Kit,
    t: &'a PocketTokens,
}

impl TokenView<'_> {
    fn section(self, kind: TokenKind, indices: Vec<usize>) -> El {
        const SWATCH_LIMIT: usize = 48;
        let count = indices.len();
        let (title, limit, mut list) = match kind {
            TokenKind::Swatch => (
                "Color Swatches",
                SWATCH_LIMIT,
                if count <= SWATCH_LIMIT && !self.compare {
                    row().flex_wrap()
                } else {
                    col()
                }
                .key("design-sys-swatches")
                .w_full()
                .min_w(0.0)
                .gap(8.0),
            ),
            TokenKind::Scale => (
                "Typography & Spacing Scales",
                40,
                col()
                    .key("design-sys-scales")
                    .w_full()
                    .min_w(0.0)
                    .radius(self.t.r_card)
                    .fill(self.t.card)
                    .border(1.0, self.t.hair),
            ),
        };
        if count <= limit {
            for index in indices {
                let tok = &self.sys.tokens[index];
                list = list.child(self.item(kind, tok).key(kind.key(&tok.name)));
            }
        } else {
            list = self
                .virtual_list(list, kind, indices)
                .role("list")
                .label(title)
                .focusable(true)
                .focus_group()
                .virtual_row_set_pos(move |i| Some((i + 1, Some(count))));
        }
        col()
            .key(kind.key("section-header"))
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .child(
                text(format!("{title} ({count})"))
                    .font(self.k.ty.small_medium)
                    .color(self.t.muted),
            )
            .child(list)
    }

    fn virtual_list(self, list: El, kind: TokenKind, indices: Vec<usize>) -> El {
        // Share only the filtered order. Rune can remount rows without rerunning the view;
        // read the current room's tokens, permissions and drafts from the runtime state.
        let conv_id = self.conv_id;
        let indices = Rc::new(indices);
        let count = indices.len();
        let labels = indices.clone();
        let keys = indices.clone();
        let list = list.virtual_row_labels(move |s: &DesktopState, i| {
            s.design_system_of(conv_id)
                .and_then(|sys| sys.tokens.get(labels[i]))
                .map_or("", |tok| tok.name.as_str())
                .into()
        });
        let key = move |s: &DesktopState, i: usize| {
            let name = s
                .design_system_of(conv_id)
                .and_then(|sys| sys.tokens.get(keys[i]))
                .map_or("", |tok| tok.name.as_str());
            kind.key(name)
        };
        let compare = self.compare;
        let mode = self.active_mode.map(str::to_owned);
        let k = self.k.clone();
        let t = *self.t;
        let build = move |s: &DesktopState, i: usize| {
            let Some(sys) = s.design_system_of(conv_id) else {
                return el();
            };
            let Some(tok) = sys.tokens.get(indices[i]) else {
                return el();
            };
            let view = TokenView {
                s,
                conv_id,
                sys,
                active_mode: mode.as_deref(),
                compare,
                k: &k,
                t: &t,
            };
            // A focusable row keeps its nested editors out of the roving group and in Tab order.
            let item = view
                .item(kind, tok)
                .role("listitem")
                .label(&tok.name)
                .focusable(true);
            kit_focus_ring_inset(item, &k)
        };
        if compare {
            // The mode cells wrap. Use measured rows rather than a fixed swatch grid.
            let height = if self.s.design_system_can_edit() {
                132.0
            } else {
                78.0
            };
            return list.growth(GrowthSpec::default()).virtual_rows(
                count,
                height,
                move |s, i| key(s, i).into(),
                build,
            );
        }
        match kind {
            TokenKind::Swatch => {
                let height = if self.s.design_system_can_edit() {
                    100.0
                } else {
                    75.0
                };
                list.virtual_grid(count, (118.0, height), move |s, i| key(s, i).into(), build)
            }
            TokenKind::Scale => {
                let height = if self.s.design_system_can_edit() {
                    44.0
                } else {
                    32.0
                };
                list.growth(GrowthSpec::default()).virtual_rows(
                    count,
                    height,
                    move |s, i| key(s, i).into(),
                    build,
                )
            }
        }
    }

    fn comparison(self, kind: TokenKind, tok: &DesignResolvedToken) -> El {
        let Self {
            s,
            conv_id,
            sys,
            k,
            t,
            ..
        } = self;
        let can_edit = s.design_system_can_edit();
        let mut header = row()
            .key(format!("design-compare-heading-{}", tok.name))
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .child(
                text(&tok.name)
                    .font(k.ty.small_medium)
                    .color(t.text)
                    .truncate()
                    .grow(1.0)
                    .fluid(),
            );
        if matches!(kind, TokenKind::Scale) {
            header = header.child(pill_badge(&tok.token_type, t.faint, t.well, t.hair, k, t));
        }
        let mut cells = row()
            .key(format!("design-compare-cells-{}", tok.name))
            .w_full()
            .min_w(0.0)
            .flex_wrap()
            .gap(8.0);
        for mode in &sys.modes {
            let mut cell = col()
                .key(format!("design-compare-{mode}-{}", tok.name))
                .w(148.0)
                .min_w(148.0)
                .grow(1.0)
                .gap(4.0)
                .child(
                    text(mode)
                        .font(k.ty.small_medium)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                );
            if matches!(kind, TokenKind::Swatch) {
                let edited = can_edit
                    .then(|| system_edit::edited_hex(s, conv_id, tok, mode))
                    .flatten();
                let color = edited
                    .as_deref()
                    .or_else(|| token_color_hex(tok, Some(mode)))
                    .and_then(parse_hex_color)
                    .unwrap_or(t.card_raised);
                cell = cell.child(el().w_full().h(36.0).fill(color));
            }
            cells = cells.child(cell.child(if can_edit {
                swatch_editor(s, conv_id, sys, tok, mode, k, t)
            } else {
                text(token_display_value(tok, Some(mode)))
                    .font(k.ty.small.mono())
                    .color(t.muted)
                    .w_full()
                    .flow()
            }));
        }
        col()
            .w_full()
            .min_w(0.0)
            .padding(8.0)
            .gap(4.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
            .child(header)
            .child(cells)
    }

    fn item(self, kind: TokenKind, tok: &DesignResolvedToken) -> El {
        if self.compare {
            return self.comparison(kind, tok);
        }
        let Self {
            s,
            conv_id,
            sys,
            active_mode,
            k,
            t,
            ..
        } = self;
        let edit_mode = active_mode.unwrap_or_default();
        let can_edit = s.design_system_can_edit();
        match kind {
            TokenKind::Swatch => {
                let edited = can_edit
                    .then(|| system_edit::edited_hex(s, conv_id, tok, edit_mode))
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

                col()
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
                                swatch_editor(s, conv_id, sys, tok, edit_mode, k, t)
                            } else {
                                text(disp_val)
                                    .font(TextStyle::new(9.5, 500.0).mono().lh(12.0))
                                    .color(t.muted)
                                    .truncate()
                                    .fluid()
                            }),
                    )
            }
            TokenKind::Scale => {
                let val = token_display_value(tok, active_mode);
                row()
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
                        scale_editor(s, conv_id, sys, tok, edit_mode, k, t)
                    } else {
                        text(val)
                            .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                            .color(t.muted)
                            .truncate()
                            .fluid()
                            .max_w(140.0)
                    })
            }
        }
    }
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

    fn token_runtime(role: &str, count: usize) -> Runtime<DesktopState> {
        let mut s = seeded();
        let id = s.app.active_session.unwrap_or(101);
        s.app.user.role = role.into();
        s.design.system_selected_mode = Some("dark".into());
        let sys = s
            .design
            .system_by_room
            .get_mut(&id)
            .unwrap()
            .system
            .as_mut()
            .unwrap();
        let color = sys.tokens[0].clone();
        let scale = sys.tokens[2].clone();
        sys.tokens.clear();
        for i in 0..count {
            for (prefix, sample) in [("color", &color), ("space", &scale)] {
                let mut tok = sample.clone();
                tok.name = format!("{prefix}.{i}");
                sys.tokens.push(tok);
            }
        }
        let mut rt = Runtime::new(
            s,
            |s, _| {
                let id = s.app.active_session.unwrap_or(101);
                let k = crate::theme_kit::build_kit_cached_for_state(s);
                let t = k.ext::<crate::theme_kit::PocketTokens>();
                super::render_system_tab(s, id, s.design.system_by_room.get(&id), &k, &t)
            },
            (420.0, 540.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt
    }

    fn mounted(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    #[test]
    fn viewer_reads_full_guidelines_component_tokens_and_notes_without_editors() {
        use pp_protocol::types::{DesignComponentSpec, DesignSystemProblem};
        let mut rt = token_runtime("viewer", 2);
        let guidelines = format!("{}End of the guidelines", "Rules. ".repeat(210));
        rt.update(|s, _| {
            let id = s.app.active_session.unwrap();
            let sys = s
                .design
                .system_by_room
                .get_mut(&id)
                .unwrap()
                .system
                .as_mut()
                .unwrap();
            sys.guidelines.clone_from(&guidelines);
            sys.components.push(DesignComponentSpec {
                slug: "action".into(),
                name: "Action".into(),
                states: vec!["Hover".into()],
                tokens: vec!["color.1".into(), "space.1".into()],
                ..Default::default()
            });
            sys.notes.push(DesignSystemProblem {
                file: Some("tokens.json".into()),
                token: Some("color.1".into()),
                message: "Use on the main surface".into(),
                fix: Some("Check contrast".into()),
                ..Default::default()
            });
            sys.problems.push(DesignSystemProblem {
                level: "error".into(),
                message: "Missing token".into(),
                ..Default::default()
            });
        });
        rt.frame(0.25);
        assert!(mounted(&rt, "design-sys-prob-0"));
        assert!(mounted(&rt, "design-sys-note-0"));
        let elements = rt.elements();
        for expected in [
            guidelines.as_str(),
            "Hover",
            "Tokens: color.1, space.1",
            "tokens.json",
            "Use on the main surface",
            "Fix: Check contrast",
            "Missing token",
        ] {
            assert!(
                elements
                    .iter()
                    .any(|el| !el.exiting && el.text.as_deref() == Some(expected)),
                "missing: {expected}"
            );
        }
        assert!(mounted(&rt, "design-sys-guidelines-readonly"));
        assert!(!mounted(
            &token_runtime("owner", 2),
            "design-sys-guidelines-readonly"
        ));
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "design-system-scroll",
            "viewer notes",
        );
    }

    #[test]
    fn system_search_filters_offscreen_tokens_across_modes_and_component_descriptions() {
        let mut rt = token_runtime("viewer", 300);
        rt.update(|s, _| {
            let id = s.app.active_session.unwrap();
            let sys = s
                .design
                .system_by_room
                .get_mut(&id)
                .unwrap()
                .system
                .as_mut()
                .unwrap();
            sys.components
                .push(pp_protocol::types::DesignComponentSpec {
                    slug: "action".into(),
                    name: "Action".into(),
                    description: "Primary control".into(),
                    ..Default::default()
                });
            let last = sys.tokens.last_mut().unwrap();
            last.modes.entry("light".into()).or_default().alias = Some("space.large".into());
        });
        rt.frame(0.15);
        let search = |rt: &mut Runtime<DesktopState>, query: &str| {
            rt.click("design-sys-search");
            rt.key(rune::KeyEvent {
                key: rune::Key::Text(query.into()),
                mods: rune::Mods::NONE,
            });
            rt.frame(0.2);
        };
        search(&mut rt, "LARGE space.299");
        assert!(mounted(&rt, "design-scale-space.299"));
        assert!(!mounted(&rt, "design-swatch-color.0"));
        assert!(!mounted(&rt, "design-comp-action"));
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "design-system-scroll",
            "token search",
        );
        rt.click("design-sys-search-clear");
        rt.frame(0.3);
        search(&mut rt, "Primary control");
        assert!(mounted(&rt, "design-comp-action"));
        assert!(!mounted(&rt, "design-scale-space.299"));
        search(&mut rt, "xyz");
        assert!(mounted(&rt, "design-sys-no-results"));
        rt.click("design-sys-search-clear");
        rt.frame(0.4);
        assert!(mounted(&rt, "design-swatch-color.0"));
        assert!(rt.state.design.system_drafts.is_empty());
    }

    #[test]
    fn both_keeps_virtual_tokens_searchable_and_read_only_for_viewers() {
        let mut rt = token_runtime("viewer", 300);
        rt.click("design-sys-compare-modes");
        rt.frame(0.2);
        assert!(!mounted(&rt, "design-swatch-color.299"));
        assert!(!mounted(&rt, "design-scale-space.299"));
        rt.click("design-sys-search");
        rt.key(rune::KeyEvent {
            key: rune::Key::Text("color.299".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.4);
        assert!(mounted(&rt, "design-swatch-color.299"));
        let elements = rt.elements();
        for value in ["Both", "#e85d3c", "#f07a5c"] {
            assert!(
                elements
                    .iter()
                    .any(|e| !e.exiting && e.text.as_deref() == Some(value))
            );
        }
        assert!(
            !elements.iter().any(|e| e
                .key
                .as_deref()
                .is_some_and(|key| key.starts_with("design-sys-value-")
                    || key.starts_with("design-sys-reset-")))
        );
        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "design-system-scroll",
            "viewer comparison",
        );
    }

    #[test]
    fn all_modes_wrap_and_edit_independently() {
        let mut rt = token_runtime("owner", 1);
        let id = rt.state.app.active_session.unwrap();
        rt.update(move |s, _| {
            let sys = s
                .design
                .system_by_room
                .get_mut(&id)
                .unwrap()
                .system
                .as_mut()
                .unwrap();
            sys.modes.push("both".into());
            for tok in &mut sys.tokens {
                tok.modes.insert("both".into(), tok.modes["light"].clone());
            }
        });
        rt.frame(0.1);
        rt.click("design-sys-compare-modes");
        rt.frame(0.2);
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("All"))
        );
        for width in [420.0, 840.0] {
            rt.set_viewport((width, 1000.0), 1.0);
            rt.frame(0.4);
            let elements = rt.elements();
            for name in ["color.0", "space.0"] {
                let field = |mode: &str| {
                    let key = format!("design-sys-value-{mode}-{name}");
                    elements
                        .iter()
                        .find(|e| !e.exiting && e.key.as_deref() == Some(&key))
                        .unwrap()
                        .rect
                };
                let [x, y, w, _] = field("light");
                assert!(field("dark")[0] >= x + w && field("dark")[1] == y);
                assert_eq!(
                    field("both")[1] > y,
                    width == 420.0,
                    "width {width}, token {name}, light {:?}, dark {:?}, third {:?}",
                    field("light"),
                    field("dark"),
                    field("both")
                );
                assert!(!mounted(&rt, &format!("design-sys-reset-light-{name}")));
                assert!(mounted(&rt, &format!("design-sys-reset-dark-{name}")));
            }
            crate::text_flow::check::assert_no_horizontal_overflow(
                &rt,
                "design-system-scroll",
                "owner comparison",
            );
        }
        rt.click("design-sys-value-dark-space.0");
        rt.key(rune::KeyEvent {
            key: rune::Key::Text("9".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.6);
        let draft = rt.state.design_system_draft(id).unwrap();
        assert_eq!(draft.values.len(), 1);
        assert!(draft.values[&("dark".into(), "space.0".into())].contains('9'));
        rt.click("design-sys-mode-both");
        rt.frame(0.8);
        assert!(mounted(&rt, "design-sys-value-both-space.0"));
        assert!(!mounted(&rt, "design-sys-value-dark-space.0"));
    }

    #[test]
    fn token_lists_small_keep_all_rows_and_editors() {
        let rt = token_runtime("owner", 40);
        for name in ["color.39", "space.39"] {
            assert!(mounted(&rt, &format!("design-sys-value-dark-{name}")));
        }
    }

    #[test]
    fn token_lists_large_viewer_reaches_unmounted_items_with_end() {
        let mut rt = token_runtime("viewer", 300);
        assert!(!mounted(&rt, "design-swatch-color.299"));
        assert!(!mounted(&rt, "design-scale-space.299"));
        for (list, target) in [
            ("Color Swatches", "design-swatch-color.299"),
            ("Typography & Spacing Scales", "design-scale-space.299"),
        ] {
            rt.focus_by_role("list", list);
            rt.key(rune::KeyEvent {
                key: rune::Key::End,
                mods: rune::Mods::NONE,
            });
            rt.frame(0.1);
            assert_eq!(rt.presented_focus_key(), Some(target));
            assert!(rt.scroll_offset_f64("design-system-scroll").unwrap().1 > 0.0);
            assert!(!rt.elements().iter().any(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("design-sys-value-"))
            }));
        }
    }

    #[test]
    fn token_lists_offscreen_editors_keep_focus_and_mode_drafts() {
        let mut rt = token_runtime("owner", 300);
        let id = rt.state.app.active_session.unwrap_or(101);
        for (row, name) in [
            ("design-swatch-color.299", "color.299"),
            ("design-scale-space.299", "space.299"),
        ] {
            let field = format!("design-sys-value-dark-{name}");
            assert!(!mounted(&rt, &field));
            rt.update(|_, tx| tx.scroll_center_in_instant("design-system-scroll", row));
            rt.frame(0.1);
            assert!(mounted(&rt, &format!("design-sys-reset-dark-{name}")));
            rt.click(&field);
            rt.frame(0.1);
            rt.update(|_, tx| tx.scroll_to_instant("design-system-scroll", 0.0, 0.0));
            rt.frame(0.1);
            assert!(rt.scroll_offset_f64("design-system-scroll").unwrap().1 < 1.0);
            rt.key(rune::KeyEvent {
                key: rune::Key::Text("9".into()),
                mods: rune::Mods::NONE,
            });
            rt.frame(0.1);
            let draft = rt.state.design_system_draft(id).unwrap();
            assert!(draft.values[&("dark".into(), name.into())].contains('9'));
            assert!(!draft.values.contains_key(&("light".into(), name.into())));
        }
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
