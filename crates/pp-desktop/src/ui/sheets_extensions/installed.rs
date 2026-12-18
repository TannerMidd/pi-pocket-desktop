use pp_protocol::types::{
    ExtensionModuleRow, ExtensionsResponse,
};
use pp_state::AppAction;
use rune::{Color, Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;

use super::widgets::{is_drop_in, resolve_selected_file, wrapped_text, icon_badge_pill, secondary_button};
use super::inspector::render_inspector_pane;

// ---------------------------------------------------------------------------
// Tab 0: Installed Extensions (2-Pane Split, h(540.0))
// ---------------------------------------------------------------------------

pub(super) fn render_installed_tab(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let Some(ext) = s.app.extensions.as_ref() else {
        return col()
            .key("ext-installed-loading")
            .w_full()
            .h(540.0)
            .shrink()
            .min_h(0.0)
            .center()
            .gap(10.0)
            .child(
                text("Loading installed extensions…")
                    .font(k.ty.ui_medium)
                    .color(t.muted),
            )
            .child(secondary_button(
                "ext-installed-retry",
                "Load extensions",
                k,
                t,
                |st| {
                    st.dispatch(AppAction::LoadExtensions);
                },
            ));
    };

    let left_col = render_module_list_pane(s, ext, k, t);
    let right_col = render_inspector_pane(s, ext, k, t);

    row()
        .key("ext-installed-split")
        .w_full()
        .h(540.0)
        .shrink()
        .min_h(0.0)
        .child(left_col)
        .child(right_col)
}

fn render_module_list_pane(
    s: &DesktopState,
    ext: &ExtensionsResponse,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let search_input = col()
        .key("ext-installed-search-wrap")
        .w_full()
        .child(
            TextInput::new(&s.ext_search_edit)
                .placeholder("Filter extensions…")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.ext_search_edit)
                .build(k),
        );

    let filter_pill = |code: u8, label: &'static str| -> El {
        let active = s.ext_state_filter == code;
        row()
            .key(format!("ext-state-filter-{code}"))
            .px(9.0)
            .py(3.0)
            .radius(t.r_pill)
            .fill(if active { t.brand_soft } else { t.card })
            .border(
                1.0,
                if active {
                    t.brand.alpha(0.45)
                } else {
                    t.hair
                },
            )
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.ext_state_filter = code;
            })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if active { t.brand } else { t.muted }),
            )
    };

    let filter_bar = col()
        .key("ext-list-filters")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(search_input)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(filter_pill(0, "All"))
                .child(filter_pill(1, "On"))
                .child(filter_pill(2, "Off"))
                .child(el().grow(1.0))
                .child(
                    text(format!("{} total", ext.modules.len()))
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );

    let needle = s.ext_search_edit.text.trim().to_ascii_lowercase();
    let filtered: Vec<&ExtensionModuleRow> = ext
        .modules
        .iter()
        .filter(|m| {
            let state_ok = match s.ext_state_filter {
                1 => m.enabled,
                2 => !m.enabled,
                _ => true,
            };
            if !state_ok {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            m.title.to_ascii_lowercase().contains(&needle)
                || m.file.to_ascii_lowercase().contains(&needle)
                || m.summary.to_ascii_lowercase().contains(&needle)
                || m.source.to_ascii_lowercase().contains(&needle)
        })
        .collect();

    let builtins: Vec<&ExtensionModuleRow> = filtered
        .iter()
        .copied()
        .filter(|m| !is_drop_in(m))
        .collect();
    let dropins: Vec<&ExtensionModuleRow> = filtered
        .iter()
        .copied()
        .filter(|m| is_drop_in(m))
        .collect();

    let selected_file = resolve_selected_file(s, ext);

    let mut list_inner = col().w_full().padding(10.0).gap(12.0);
    if filtered.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(28.0).center().child(
                text(if ext.modules.is_empty() {
                    "No extensions reported by server"
                } else {
                    "No matching extensions"
                })
                .font(k.ty.small)
                .color(t.muted),
            ),
        );
    } else {
        if !builtins.is_empty() {
            let mut group = col().w_full().gap(3.0).child(
                row()
                    .w_full()
                    .px(6.0)
                    .pb(2.0)
                    .items_center()
                    .justify_between()
                    .child(
                        text("BUILT-IN")
                            .font(k.ty.small_medium)
                            .color(t.faint),
                    )
                    .child(
                        text(builtins.len().to_string())
                            .font(k.ty.small)
                            .color(t.faint),
                    ),
            );
            for m in builtins {
                let is_sel = selected_file.is_some_and(|sf| sf == m.file.as_str());
                group = group.child(render_module_row(m, is_sel, k, t));
            }
            list_inner = list_inner.child(group);
        }

        let mut dropin_group = col().w_full().gap(3.0).child(
            row()
                .w_full()
                .px(6.0)
                .pb(2.0)
                .items_center()
                .justify_between()
                .child(
                    text("ADDED EXTENSIONS (DROP-INS)")
                        .font(k.ty.small_medium)
                        .color(t.faint),
                )
                .child(
                    text(dropins.len().to_string())
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
        if dropins.is_empty() {
            let hint = ext
                .drop_ins
                .as_deref()
                .map(|dir| format!("No matching drop-ins in {dir}"))
                .unwrap_or_else(|| "No added drop-in extensions yet.".to_string());
            dropin_group = dropin_group.child(
                col()
                    .w_full()
                    .px(8.0)
                    .py(8.0)
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(wrapped_text(hint, k.ty.small, t.faint)),
            );
        } else {
            for m in dropins {
                let is_sel = selected_file.is_some_and(|sf| sf == m.file.as_str());
                dropin_group = dropin_group.child(render_module_row(m, is_sel, k, t));
            }
        }
        list_inner = list_inner.child(dropin_group);
    }

    let scroll_list = col()
        .key("ext-module-list-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .pocket_scroll_bar(k);

    col()
        .key("ext-list-pane")
        .w(310.0)
        .h_full()
        .min_h(0.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.hair)
        .child(filter_bar)
        .child(scroll_list)
}

fn render_module_row(
    m: &ExtensionModuleRow,
    selected: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let dot_color = if m.error.is_some() {
        t.err
    } else if m.enabled {
        t.ok
    } else {
        t.faint
    };

    let display_title = if m.title.trim().is_empty() {
        m.slug()
    } else {
        m.title.as_str()
    };

    let file_cl = m.file.clone();
    let slug_cl = m.slug().to_string();
    let has_settings = m.has_settings();

    let mut trailing = row().gap(4.0).items_center();
    if m.error.is_some() {
        trailing = trailing.child(icon_badge_pill(&icons::ALERT, 12.0, t.err, t.err_soft, t));
    }
    if has_settings {
        trailing = trailing.child(icon_badge_pill(&icons::SLIDERS, 12.5, t.link, t.card, t));
    }

    row()
        .key(format!("ext-row-{}", m.file))
        .w_full()
        .px(9.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_row)
        .fill(if selected {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if selected {
                t.brand.alpha(0.45)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if selected { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.app.selected_extension_file = Some(file_cl.clone());
            st.ext_confirm_toggle = None;
            if has_settings {
                st.dispatch(AppAction::LoadExtensionSettings(slug_cl.clone()));
            }
        })
        .child(el().size(8.0, 8.0).radius(t.r_pill).fill(dot_color))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(display_title)
                        .font(k.ty.ui_medium)
                        .color(if selected { t.text } else { t.body })
                        .truncate(),
                )
                .child(
                    text(&m.file)
                        .font(k.ty.mono)
                        .color(t.faint)
                        .truncate(),
                ),
        )
        .child(trailing)
}

