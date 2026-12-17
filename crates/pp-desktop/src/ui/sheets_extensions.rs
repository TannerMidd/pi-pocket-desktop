use pp_protocol::types::{
    ExtensionModuleRow, ExtensionSettingField, ExtensionSettingsSchema, ExtensionsResponse,
    GalleryEntry, GalleryIndexResponse, GalleryInstalledItem, GalleryUpdatePreview,
};
use pp_state::AppAction;
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};
use serde_json::{Map, Number, Value, json};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

const PIP_COMPACT_OPTIONS: &[(u64, &str)] = &[
    (0, "As sessions do"),
    (40_000, "40k"),
    (60_000, "60k"),
    (100_000, "100k"),
];

/// Full-parity 960×640 Extensions Manager, Dynamic Extension Settings Schema Editor,
/// Lancet Guard Installer, and Community Extension Gallery Hub modal card.
pub fn render_extensions_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>().into_owned();

    let header = render_header(s, k, &t);
    let body = match s.ext_tab {
        1 => render_discover_tab(s, k, &t),
        2 => render_updates_tab(s, k, &t),
        _ => render_installed_tab(s, k, &t),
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

    let discover_count = s
        .app
        .gallery_index
        .as_ref()
        .map_or(0, |g| g.entries.len());

    let updates_count = s.app.gallery_index.as_ref().map_or(0, |g| {
        g.installed
            .iter()
            .filter(|item| item.update.is_some())
            .count()
    });

    let tab_btn = |idx: u8,
                   label: &'static str,
                   badge: String,
                   badge_fg: Color,
                   badge_bg: Color|
     -> El {
        let active = s.ext_tab == idx;
        row()
            .key(format!("ext-tab-{idx}"))
            .px(10.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(if active { t.brand_soft } else { Color::TRANSPARENT })
            .border(
                1.0,
                if active {
                    t.brand.alpha(0.5)
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.ext_tab = idx;
            })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if active { t.brand } else { t.text }),
            )
            .child(badge_pill(&badge, badge_fg, badge_bg, k, t))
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

    let close_btn = row()
        .key("ext-modal-close")
        .size(28.0, 28.0)
        .center()
        .radius(7.0)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(|st: &mut DesktopState| {
            st.app.active_modal = None;
            st.ext_confirm_toggle = None;
        })
        .child(icons::svg(&icons::CLOSE, 14.5, t.muted));

    let icon_badge = el()
        .size(28.0, 28.0)
        .center()
        .radius(8.0)
        .fill(t.brand_soft)
        .border(1.0, t.brand.alpha(0.28))
        .child(icons::svg(&icons::SPARKLE, 14.0, t.brand));

    row()
        .key("ext-modal-header")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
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

// ---------------------------------------------------------------------------
// Tab 0: Installed Extensions (2-Pane Split, h(540.0))
// ---------------------------------------------------------------------------

fn render_installed_tab(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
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
        .scroll_bar(k);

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

// ---------------------------------------------------------------------------
// Tab 0 Right Column: Extension Inspector
// ---------------------------------------------------------------------------

fn render_inspector_pane(
    s: &DesktopState,
    ext: &ExtensionsResponse,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let selected_file = resolve_selected_file(s, ext);
    let selected_module = selected_file.and_then(|sf| ext.modules.iter().find(|m| m.file == sf));

    let content = if let Some(m) = selected_module {
        render_module_inspector(s, ext, m, k, t)
    } else {
        col().w_full().py(48.0).center().child(
            text("Select an extension from the list to inspect its settings and capabilities.")
                .font(k.ty.small)
                .color(t.muted),
        )
    };

    col()
        .key("ext-inspector-pane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .px(14.0)
        .py(10.0)
        .child(
            col()
                .key("ext-inspector-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(content)
                .scroll_bar(k),
        )
}

fn render_module_inspector(
    s: &DesktopState,
    ext: &ExtensionsResponse,
    m: &ExtensionModuleRow,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let display_title = if m.title.trim().is_empty() {
        m.slug()
    } else {
        m.title.as_str()
    };
    let drop_in = is_drop_in(m);
    let source_label = if drop_in { "drop-in" } else { "built-in" };

    // Header section
    let status_pill = if m.required {
        badge_pill_icon(&icons::CHECK, 12.5, "Required", t.ok, t.ok_soft, k, t)
    } else if m.enabled {
        badge_pill_icon(&icons::CHECK, 12.5, "Enabled", t.ok, t.ok_soft, k, t)
    } else {
        badge_pill("Disabled", t.muted, t.card, k, t)
    };

    let mut header_badges = row()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .child(badge_pill(
            source_label,
            if drop_in { t.spark } else { t.link },
            t.card,
            k,
            t,
        ))
        .child(status_pill);

    if m.pip == Some(true) {
        header_badges = header_badges.child(badge_pill("PiP", t.brand, t.brand_soft, k, t));
    }

    let mut header_col = col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(display_title)
                                .font(k.ty.body_medium)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(
                            text(&m.file)
                                .font(k.ty.mono)
                                .color(t.muted)
                                .truncate(),
                        ),
                )
                .child(header_badges),
        );

    if let Some(path) = m.path.as_deref().filter(|p| !p.trim().is_empty()) {
        header_col = header_col.child(
            text(path)
                .font(k.ty.mono)
                .color(t.faint)
                .truncate(),
        );
    }

    if !m.summary.trim().is_empty() {
        header_col = header_col.child(wrapped_text(&m.summary, k.ty.small, t.body));
    }

    let mut body = col()
        .key(format!("ext-inspector-body-{}", m.file))
        .w_full()
        .pb(16.0)
        .gap(12.0)
        .child(header_col);

    // Error callout
    if let Some(err) = m.error.as_deref().filter(|e| !e.trim().is_empty()) {
        body = body.child(
            col()
                .key(format!("ext-err-callout-{}", m.file))
                .w_full()
                .min_w(0.0)
                .padding(11.0)
                .gap(5.0)
                .radius(10.0)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 14.0, t.err))
                        .child(
                            text("Extension load error")
                                .font(k.ty.small_medium)
                                .color(t.err),
                        ),
                )
                .child(wrapped_text(err, k.ty.mono, t.err)),
        );
    }

    // Controls bar (Enable/Disable + Reload)
    let file_cl = m.file.clone();
    let next_enabled = !m.enabled;
    let confirm_reason = toggle_confirm_reason(m, next_enabled);

    let toggle_ctrl = if m.required {
        row()
            .key(format!("ext-toggle-req-{}", m.file))
            .px(11.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .child(icons::svg(&icons::CHECK, 12.5, t.ok))
            .child(
                text("Always enabled (required)")
                    .font(k.ty.small_medium)
                    .color(t.muted),
            )
    } else {
        let label = if m.enabled { "Disable" } else { "Enable" };
        let is_on = m.enabled;
        row()
            .key(format!("ext-toggle-{}", m.file))
            .px(12.0)
            .py(6.0)
            .gap(7.0)
            .items_center()
            .radius(t.r_control)
            .fill(if is_on { t.card } else { t.brand })
            .border(1.0, if is_on { t.hair_strong } else { t.brand })
            .hover_fill(if is_on { k.c.hover } else { t.brand })
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                if let Some(reason) = confirm_reason {
                    st.ext_confirm_toggle =
                        Some((file_cl.clone(), next_enabled, reason.to_string()));
                } else {
                    st.ext_confirm_toggle = None;
                    st.dispatch(AppAction::SetExtensionEnabled {
                        file: file_cl.clone(),
                        enabled: next_enabled,
                    });
                }
            })
            .child(if is_on {
                el().size(7.0, 7.0).radius(t.r_pill).fill(t.ok)
            } else {
                icons::svg(&icons::CHECK, 12.5, t.brand_ink)
            })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if is_on { t.text } else { t.brand_ink }),
            )
    };

    let mut controls_bar = row()
        .key(format!("ext-controls-{}", m.file))
        .w_full()
        .gap(8.0)
        .items_center()
        .child(toggle_ctrl);

    if m.enabled {
        let reload_file = m.file.clone();
        controls_bar = controls_bar.child(secondary_icon_button(
            format!("ext-reload-{}", m.file),
            &icons::RELOAD,
            13.5,
            "Reload",
            k,
            t,
            move |st| {
                st.dispatch(AppAction::ReloadExtension(reload_file.clone()));
            },
        ));
    }

    body = body.child(controls_bar);

    // Inline amber confirmation card if pending for this module
    if let Some((pending_file, pending_enabled, reason)) = s.ext_confirm_toggle.as_ref()
        && pending_file == &m.file
    {
        let pf = pending_file.clone();
        let pe = *pending_enabled;
        let heading = if pe {
            format!("Confirm enabling {}", m.file)
        } else {
            format!("Confirm disabling {}", m.file)
        };
        body = body.child(
            col()
                .key("ext-confirm-card")
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
                .radius(10.0)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.55))
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 14.0, t.warn))
                        .child(text(heading).font(k.ty.small_medium).color(t.warn).flow()),
                )
                .child(wrapped_text(reason, k.ty.small, t.text))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            row()
                                .key("ext-confirm-yes")
                                .px(12.0)
                                .py(6.0)
                                .radius(t.r_control)
                                .fill(t.warn)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .on_press(move |st: &mut DesktopState| {
                                    st.ext_confirm_toggle = None;
                                    st.dispatch(AppAction::SetExtensionEnabled {
                                        file: pf.clone(),
                                        enabled: pe,
                                    });
                                })
                                .child(
                                    text(if pe {
                                        "Confirm & Enable"
                                    } else {
                                        "Confirm & Disable"
                                    })
                                    .font(k.ty.small_medium)
                                    .color(t.ink_on(t.warn)),
                                ),
                        )
                        .child(secondary_button(
                            "ext-confirm-no",
                            "Cancel",
                            k,
                            t,
                            |st| {
                                st.ext_confirm_toggle = None;
                            },
                        )),
                ),
        );
    }

    // Special built-in cards
    if m.file == "guard.ts" {
        body = body.child(render_guard_card(s, ext, k, t));
    } else if m.file == "pip.ts" {
        body = body.child(render_pip_card(s, k, t));
    }

    // Dynamic Extension Settings Form
    if m.has_settings() {
        body = body.child(render_extension_settings_card(s, m, k, t));
    }

    // Capabilities summary
    body = body.child(render_capabilities_card(m, k, t));

    body
}

fn toggle_confirm_reason(m: &ExtensionModuleRow, next_enabled: bool) -> Option<&'static str> {
    if m.file == "guard.ts" && !next_enabled {
        return Some(
            "Turning off Lancet Guard stops automatic safety classification of shell commands and risky tool calls.",
        );
    }
    if m.file == "anthropic-subscription.ts" && next_enabled {
        return Some(
            "Turning on Anthropic Subscription routes Claude requests through your personal subscription session rather than an API key.",
        );
    }
    if is_drop_in(m) && next_enabled {
        return Some(
            "Drop-in extensions run directly inside your Pi Pocket server process with access to your workspace and environment.",
        );
    }
    None
}

// ---------------------------------------------------------------------------
// Built-in Special Cards: Lancet Guard & PiP
// ---------------------------------------------------------------------------

fn render_guard_card(
    s: &DesktopState,
    ext: &ExtensionsResponse,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let guard = &ext.guard;

    let (status_label, status_fg, status_bg) = if guard.ready {
        ("Ready", t.ok, t.ok_soft)
    } else if guard.enabled {
        ("Enabled · Needs setup", t.warn, t.warn_soft)
    } else if guard.available {
        ("Available", t.muted, t.well)
    } else {
        ("Unavailable", t.err, t.err_soft)
    };

    let model_state = guard
        .model
        .as_ref()
        .and_then(|v| v.get("state").and_then(|x| x.as_str()).or_else(|| v.as_str()));
    let model_detail = guard
        .model
        .as_ref()
        .and_then(|v| v.get("detail").and_then(|x| x.as_str()));

    let status_pill = if guard.ready {
        badge_pill_icon(&icons::CHECK, 12.5, status_label, status_fg, status_bg, k, t)
    } else {
        badge_pill(status_label, status_fg, status_bg, k, t)
    };

    let mut status_badges = row()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .child(status_pill);
    if let Some(mode) = guard.mode.as_deref().filter(|v| !v.is_empty()) {
        status_badges = status_badges.child(badge_pill(mode, t.link, t.well, k, t));
    }
    if let Some(ms) = model_state.filter(|v| !v.is_empty()) {
        let ms_fg = if ms.eq_ignore_ascii_case("ready") || ms.eq_ignore_ascii_case("installed") {
            t.ok
        } else if ms.eq_ignore_ascii_case("error") || ms.eq_ignore_ascii_case("missing") {
            t.warn
        } else {
            t.link
        };
        status_badges = status_badges.child(badge_pill(
            &format!("Model: {ms}"),
            ms_fg,
            t.well,
            k,
            t,
        ));
    }

    let mut card = col()
        .key("ext-guard-card")
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(10.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .gap(7.0)
                        .items_center()
                        .child(
                            el().size(22.0, 22.0)
                                .center()
                                .radius(6.0)
                                .fill(t.brand_soft)
                                .child(icons::svg(&icons::SHIELD, 14.0, t.brand)),
                        )
                        .child(
                            text("Lancet Guard Model & Policy")
                                .font(k.ty.ui_medium)
                                .color(t.text),
                        ),
                )
                .child(status_badges),
        );

    if let Some(detail) = guard.detail.as_deref().filter(|d| !d.trim().is_empty()) {
        card = card.child(wrapped_text(detail, k.ty.small, t.muted));
    }
    if let Some(md) = model_detail.filter(|d| !d.trim().is_empty()) {
        card = card.child(
            col()
                .w_full()
                .padding(8.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(wrapped_text(md, k.ty.mono, t.body)),
        );
    }

    let install_label = if guard.ready {
        "Re-verify / Update LANCET Model"
    } else {
        "Set up / Download LANCET Model"
    };
    card = card.child(
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(primary_button(
                "ext-guard-install-model",
                install_label,
                k,
                t,
                |st| {
                    st.dispatch(AppAction::InstallGuardModel);
                },
            )),
    );

    // approvalRule segmented toggle ("anyone" vs "others")
    let cur_rule = s
        .app
        .server_meta
        .approval_rule
        .as_deref()
        .unwrap_or("anyone");
    let is_others = cur_rule.eq_ignore_ascii_case("others");

    let rule_pill = |key: &'static str, label: &'static str, value: &'static str, active: bool| -> El {
        row()
            .key(key)
            .px(10.0)
            .py(5.0)
            .radius(t.r_row)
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
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.app.server_meta.approval_rule = Some(value.to_string());
                st.dispatch(AppAction::UpdateServerSetting {
                    key: "approvalRule".to_string(),
                    value: json!(value),
                });
            })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if active { t.brand } else { t.muted }),
            )
    };

    card = card.child(
        col()
            .w_full()
            .min_w(0.0)
            .pt(6.0)
            .gap(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
            .child(
                text("Approval rule")
                    .font(k.ty.small_medium)
                    .color(t.text),
            )
            .child(wrapped_text(
                "Choose whether any signed-in teammate can approve a guarded action, or whether someone other than the requester must approve.",
                k.ty.small,
                t.muted,
            ))
            .child(
                row()
                    .items_center()
                    .child(
                        row()
                            .padding(2.0)
                            .gap(2.0)
                            .items_center()
                            .radius(t.r_control)
                            .fill(t.well)
                            .border(1.0, t.hair)
                            .child(rule_pill(
                                "ext-guard-approval-anyone",
                                "Anyone",
                                "anyone",
                                !is_others,
                            ))
                            .child(rule_pill(
                                "ext-guard-approval-others",
                                "Requires someone else",
                                "others",
                                is_others,
                            )),
                    ),
            ),
    );

    card
}

fn render_pip_card(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let cur = s.app.server_meta.pip_compact_at;

    let mut seg = row()
        .padding(2.0)
        .gap(2.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair);
    for &(tokens, label) in PIP_COMPACT_OPTIONS {
        let active = cur == tokens;
        seg = seg.child(
            row()
                .key(format!("ext-pip-compact-{tokens}"))
                .px(10.0)
                .py(5.0)
                .radius(t.r_row)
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
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.app.server_meta.pip_compact_at = tokens;
                    st.dispatch(AppAction::UpdateServerSetting {
                        key: "pipCompactAt".to_string(),
                        value: json!(tokens),
                    });
                })
                .child(
                    text(label)
                        .font(k.ty.small_medium)
                        .color(if active { t.brand } else { t.muted }),
                ),
        );
    }

    col()
        .key("ext-pip-card")
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(8.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .gap(7.0)
                .items_center()
                .child(
                    el().size(22.0, 22.0)
                        .center()
                        .radius(6.0)
                        .fill(t.brand_soft)
                        .child(icons::svg(&icons::PIP, 14.0, t.brand)),
                )
                .child(
                    text("Compact PiP's context")
                        .font(k.ty.ui_medium)
                        .color(t.text),
                ),
        )
        .child(wrapped_text(
            "Automatically compact the Picture-in-Picture assistant once its idle context exceeds this token threshold.",
            k.ty.small,
            t.muted,
        ))
        .child(row().items_center().flex_wrap().child(seg))
}

// ---------------------------------------------------------------------------
// Dynamic Extension Settings Schema Editor
// ---------------------------------------------------------------------------

fn render_extension_settings_card(
    s: &DesktopState,
    m: &ExtensionModuleRow,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let slug = m.slug().to_string();
    let Some(schema) = s.app.extension_settings.get(&slug) else {
        let slug_load = slug.clone();
        return col()
            .key(format!("ext-settings-unloaded-{slug}"))
            .w_full()
            .min_w(0.0)
            .padding(13.0)
            .gap(8.0)
            .radius(10.0)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .gap(7.0)
                            .items_center()
                            .child(
                                el().size(22.0, 22.0)
                                    .center()
                                    .radius(6.0)
                                    .fill(t.brand_soft)
                                    .child(icons::svg(&icons::SLIDERS, 14.0, t.brand)),
                            )
                            .child(text("Settings").font(k.ty.ui_medium).color(t.text)),
                    )
                    .child(secondary_icon_button(
                        format!("ext-load-settings-{slug}"),
                        &icons::RELOAD,
                        13.0,
                        "Load settings",
                        k,
                        t,
                        move |st| {
                            st.dispatch(AppAction::LoadExtensionSettings(slug_load.clone()));
                        },
                    )),
            )
            .child(wrapped_text(
                "This extension exposes configurable settings. Load its schema to inspect or edit values.",
                k.ty.small,
                t.muted,
            ));
    };

    let drafts_for_slug = s.ext_setting_drafts.get(&slug);
    let dirty_count = drafts_for_slug.map_or(0, |map| map.len());
    let has_changes = dirty_count > 0;

    let mut card = col()
        .key(format!("ext-settings-card-{slug}"))
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(12.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .gap(7.0)
                        .items_center()
                        .child(
                            el().size(22.0, 22.0)
                                .center()
                                .radius(6.0)
                                .fill(t.brand_soft)
                                .child(icons::svg(&icons::SLIDERS, 14.0, t.brand)),
                        )
                        .child(text("Extension Settings").font(k.ty.ui_medium).color(t.text)),
                )
                .child(if has_changes {
                    badge_pill(
                        &format!("{dirty_count} unsaved"),
                        t.warn,
                        t.warn_soft,
                        k,
                        t,
                    )
                } else {
                    badge_pill(
                        &format!("{} fields", schema.fields.len()),
                        t.muted,
                        t.well,
                        k,
                        t,
                    )
                }),
        );

    if schema.fields.is_empty() {
        card = card.child(wrapped_text(
            "No configurable fields declared.",
            k.ty.small,
            t.muted,
        ));
    } else {
        for field in &schema.fields {
            card = card.child(render_setting_field(s, &slug, schema, field, k, t));
        }
    }

    // Save / Discard footer
    let slug_save = slug.clone();
    let save_btn = if has_changes {
        primary_icon_button(
            format!("ext-set-save-{slug}"),
            &icons::CHECK,
            13.0,
            "Save settings",
            k,
            t,
            move |st| {
                save_extension_settings_draft(st, &slug_save);
            },
        )
    } else {
        row()
            .key(format!("ext-set-save-disabled-{slug}"))
            .px(12.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(icons::svg(&icons::CHECK, 13.0, t.faint))
            .child(
                text("Save settings")
                    .font(k.ty.small_medium)
                    .color(t.faint),
            )
    };

    let mut footer = row()
        .w_full()
        .pt(6.0)
        .gap(8.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(save_btn);

    if has_changes {
        let slug_discard = slug.clone();
        footer = footer.child(secondary_button(
            format!("ext-set-discard-{slug}"),
            "Discard changes",
            k,
            t,
            move |st| {
                st.sync_extension_setting_edits(&slug_discard);
            },
        ));
    }

    card.child(footer)
}

fn render_setting_field(
    s: &DesktopState,
    slug: &str,
    schema: &ExtensionSettingsSchema,
    field: &ExtensionSettingField,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let draft_val = s
        .ext_setting_drafts
        .get(slug)
        .and_then(|map| map.get(&field.name));
    let is_set = schema.set.iter().any(|name| name == &field.name);
    let is_cleared = draft_val.is_some_and(Value::is_null);

    let mut label_row = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(
            text(&field.label)
                .font(k.ty.small_medium)
                .color(t.text)
                .flow(),
        )
        .child(
            text(&field.name)
                .font(k.ty.mono)
                .color(t.faint)
                .truncate(),
        )
        .child(el().grow(1.0));

    if field.secret == Some(true) {
        label_row = label_row.child(badge_pill_icon(
            &icons::KEY,
            11.5,
            "Secret",
            t.warn,
            t.warn_soft,
            k,
            t,
        ));
    }
    if is_cleared {
        label_row = label_row.child(badge_pill("Will clear", t.err, t.err_soft, k, t));
    } else if is_set {
        label_row = label_row.child(badge_pill_icon(
            &icons::CHECK,
            12.0,
            "Set",
            t.ok,
            t.ok_soft,
            k,
            t,
        ));
    }

    let mut field_col = col()
        .key(format!("ext-field-{slug}-{}", field.name))
        .w_full()
        .gap(5.0)
        .child(label_row);

    if let Some(desc) = field.description.as_deref().filter(|d| !d.trim().is_empty()) {
        field_col = field_col.child(wrapped_text(desc, k.ty.small, t.muted));
    }

    let slug_owned = slug.to_string();
    let name_owned = field.name.clone();

    match field.field_type.as_str() {
        "boolean" => {
            let effective_bool = if is_cleared {
                field
                    .default
                    .as_ref()
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            } else {
                draft_val
                    .or_else(|| schema.values.get(&field.name))
                    .or(field.default.as_ref())
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            };

            let next_val = !effective_bool;
            let s_cl = slug_owned.clone();
            let n_cl = name_owned.clone();

            let track = row()
                .w(34.0)
                .h(18.0)
                .px(2.0)
                .items_center()
                .justify_start()
                .radius(t.r_pill)
                .fill(if effective_bool { t.brand } else { t.card })
                .border(1.0, if effective_bool { t.brand } else { t.hair_strong })
                .child(if effective_bool { el().grow(1.0) } else { el() })
                .child(
                    el().size(12.0, 12.0)
                        .radius(t.r_pill)
                        .fill(if effective_bool { t.brand_ink } else { t.muted }),
                );

            let toggle_pill = row()
                .key(format!("ext-set-bool-{slug}-{}", field.name))
                .px(9.0)
                .py(5.0)
                .gap(8.0)
                .items_center()
                .radius(8.0)
                .fill(if effective_bool { t.brand_soft } else { t.well })
                .border(
                    1.0,
                    if effective_bool {
                        t.brand.alpha(0.5)
                    } else {
                        t.hair_strong
                    },
                )
                .hover_fill(if effective_bool {
                    t.brand_soft
                } else {
                    k.c.hover
                })
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.ext_setting_drafts
                        .entry(s_cl.clone())
                        .or_default()
                        .insert(n_cl.clone(), Value::Bool(next_val));
                })
                .child(track)
                .child(
                    text(if effective_bool { "On" } else { "Off" })
                        .font(k.ty.small_medium)
                        .color(if effective_bool { t.brand } else { t.muted }),
                );

            let mut ctrl_row = row().w_full().gap(8.0).items_center().child(toggle_pill);
            if let Some(reset_btn) =
                render_field_reset_btn(slug, &field.name, is_set, is_cleared, k, t)
            {
                ctrl_row = ctrl_row.child(reset_btn);
            }
            field_col = field_col.child(ctrl_row);
        }
        "choice" => {
            let effective_choice = if is_cleared {
                field
                    .default
                    .as_ref()
                    .and_then(Value::as_str)
                    .unwrap_or("")
            } else {
                draft_val
                    .or_else(|| schema.values.get(&field.name))
                    .or(field.default.as_ref())
                    .and_then(Value::as_str)
                    .unwrap_or("")
            };

            let mut pills = row().w_full().gap(6.0).items_center().flex_wrap();
            for choice in field.choices.as_deref().unwrap_or(&[]) {
                let active = effective_choice == choice.value;
                let s_cl = slug_owned.clone();
                let n_cl = name_owned.clone();
                let val_cl = choice.value.clone();
                let pill_label = if choice.label.trim().is_empty() {
                    choice.value.as_str()
                } else {
                    choice.label.as_str()
                };

                pills = pills.child(
                    row()
                        .key(format!("ext-set-choice-{slug}-{}-{}", field.name, choice.value))
                        .px(10.0)
                        .py(5.0)
                        .radius(t.r_pill)
                        .fill(if active { t.brand_soft } else { t.well })
                        .border(
                            1.0,
                            if active {
                                t.brand.alpha(0.5)
                            } else {
                                t.hair
                            },
                        )
                        .hover_fill(if active { t.brand_soft } else { k.c.hover })
                        .fluid()
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState| {
                            st.ext_setting_drafts
                                .entry(s_cl.clone())
                                .or_default()
                                .insert(n_cl.clone(), Value::String(val_cl.clone()));
                        })
                        .child(
                            text(pill_label)
                                .font(k.ty.small_medium)
                                .color(if active { t.brand } else { t.text })
                                .truncate(),
                        ),
                );
            }
            if let Some(reset_btn) =
                render_field_reset_btn(slug, &field.name, is_set, is_cleared, k, t)
            {
                pills = pills.child(reset_btn);
            }
            field_col = field_col.child(pills);
        }
        _ => {
            // "text", "number", or any other scalar field
            let is_secret = field.secret.unwrap_or(false);
            let is_number = field.field_type == "number";
            let edit_key = format!("{slug}:{}", field.name);
            let empty_edit = TextEdit::default();
            let edit_ref = s.ext_setting_edits.get(&edit_key).unwrap_or(&empty_edit);

            let placeholder = if is_cleared {
                "Cleared (will reset on save)".to_string()
            } else if is_secret && is_set {
                "Set: type to replace".to_string()
            } else if let Some(ph) = field.placeholder.as_deref().filter(|p| !p.is_empty()) {
                ph.to_string()
            } else if is_number {
                match (field.min, field.max) {
                    (Some(lo), Some(hi)) => format!("Number ({lo}..{hi})"),
                    (Some(lo), None) => format!("Number (>= {lo})"),
                    (None, Some(hi)) => format!("Number (<= {hi})"),
                    (None, None) => "Enter a number…".to_string(),
                }
            } else {
                "Enter value…".to_string()
            };

            let edit_key_edit = edit_key.clone();
            let edit_key_change = edit_key.clone();
            let s_cl = slug_owned.clone();
            let n_cl = name_owned.clone();

            let mut ti = TextInput::new(edit_ref).placeholder(placeholder).width(None);
            if is_secret {
                ti = ti.secure();
            }

            let input_el = ti
                .on_edit(move |st: &mut DesktopState| {
                    st.ext_setting_edits
                        .entry(edit_key_edit.clone())
                        .or_default()
                })
                .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let raw = st
                        .ext_setting_edits
                        .get(&edit_key_change)
                        .map(|e| e.text.clone())
                        .unwrap_or_default();
                    let drafts = st.ext_setting_drafts.entry(s_cl.clone()).or_default();
                    if is_secret && raw.is_empty() {
                        // Leaving an empty secret input should not clobber an existing secret
                        // unless the user explicitly clicks Reset / Clear.
                        drafts.remove(&n_cl);
                    } else {
                        drafts.insert(n_cl.clone(), Value::String(raw));
                    }
                    let empty = drafts.is_empty();
                    if empty {
                        st.ext_setting_drafts.remove(&s_cl);
                    }
                })
                .build(k);

            let mut input_row = row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    col()
                        .key(format!("ext-set-input-{slug}-{}", field.name))
                        .grow(1.0)
                        .min_w(0.0)
                        .child(input_el),
                );

            if let Some(reset_btn) =
                render_field_reset_btn(slug, &field.name, is_set, is_cleared, k, t)
            {
                input_row = input_row.child(reset_btn);
            }

            field_col = field_col.child(input_row);
        }
    }

    field_col
}

fn render_field_reset_btn(
    slug: &str,
    field_name: &str,
    is_set: bool,
    is_cleared: bool,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if !is_set && !is_cleared {
        return None;
    }

    let slug_cl = slug.to_string();
    let name_cl = field_name.to_string();
    let edit_key = format!("{slug}:{field_name}");

    if is_cleared {
        Some(secondary_icon_button(
            format!("ext-set-undo-{slug}-{field_name}"),
            &icons::RELOAD,
            12.5,
            "Undo",
            k,
            t,
            move |st| {
                if let Some(drafts) = st.ext_setting_drafts.get_mut(&slug_cl) {
                    drafts.remove(&name_cl);
                    if drafts.is_empty() {
                        st.ext_setting_drafts.remove(&slug_cl);
                    }
                }
            },
        ))
    } else {
        Some(danger_icon_button(
            format!("ext-set-clear-{slug}-{field_name}"),
            &icons::TRASH,
            13.0,
            "Clear",
            k,
            t,
            move |st| {
                st.ext_setting_drafts
                    .entry(slug_cl.clone())
                    .or_default()
                    .insert(name_cl.clone(), Value::Null);
                if let Some(edit) = st.ext_setting_edits.get_mut(&edit_key) {
                    edit.clear();
                }
            },
        ))
    }
}

fn save_extension_settings_draft(st: &mut DesktopState, slug: &str) {
    let Some(drafts) = st.ext_setting_drafts.get(slug).cloned() else {
        return;
    };
    if drafts.is_empty() {
        return;
    }

    let schema = st.app.extension_settings.get(slug).cloned();
    let mut patch = Map::with_capacity(drafts.len());

    for (key, val) in drafts {
        let field_meta = schema
            .as_ref()
            .and_then(|sc| sc.fields.iter().find(|f| f.name == key));
        let is_number = field_meta.is_some_and(|f| f.field_type == "number");

        let converted = if is_number {
            match val {
                Value::Null => Value::Null,
                Value::Number(n) => Value::Number(n),
                Value::String(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        Value::Null
                    } else if let Ok(i) = trimmed.parse::<i64>() {
                        Value::Number(Number::from(i))
                    } else if let Ok(f) = trimmed.parse::<f64>()
                        && f.is_finite()
                        && let Some(num) = Number::from_f64(f)
                    {
                        Value::Number(num)
                    } else {
                        let label = field_meta.map_or(key.as_str(), |f| f.label.as_str());
                        st.app
                            .push_notice("error", format!("Invalid number for \"{label}\""));
                        return;
                    }
                }
                other => other,
            }
        } else {
            val
        };

        patch.insert(key, converted);
    }

    st.dispatch(AppAction::SaveExtensionSettings {
        slug: slug.to_string(),
        patch: Value::Object(patch),
    });
}

// ---------------------------------------------------------------------------
// Extension Capabilities Summary Card
// ---------------------------------------------------------------------------

fn render_capabilities_card(m: &ExtensionModuleRow, k: &Kit, t: &PocketTokens) -> El {
    let mut tools: Vec<String> = Vec::new();
    let mut hooks: Vec<String> = Vec::new();
    let mut sections: Vec<String> = Vec::new();
    let mut wraps: Vec<String> = Vec::new();

    for info in &m.extensions {
        for tool in &info.tools {
            if !tools.contains(tool) {
                tools.push(tool.clone());
            }
        }
        for ro_tool in &info.read_only_tools {
            if !tools.contains(ro_tool) {
                tools.push(ro_tool.clone());
            }
        }
        for hook in &info.hooks {
            if !hooks.contains(hook) {
                hooks.push(hook.clone());
            }
        }
        for sec in &info.sections {
            if !sections.contains(sec) {
                sections.push(sec.clone());
            }
        }
        for w in &info.wraps {
            if !wraps.contains(w) {
                wraps.push(w.clone());
            }
        }
    }

    let commands: Vec<String> = m
        .web
        .as_ref()
        .map(|w| w.commands.clone())
        .unwrap_or_default();
    let routes: Vec<String> = m
        .web
        .as_ref()
        .map(|w| w.routes.clone())
        .unwrap_or_default();
    let client_ui = m.web.as_ref().and_then(|w| w.client.as_deref());

    let mut card = col()
        .key(format!("ext-caps-{}", m.file))
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(10.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .gap(7.0)
                .items_center()
                .child(
                    el().size(22.0, 22.0)
                        .center()
                        .radius(6.0)
                        .fill(t.brand_soft)
                        .child(icons::svg(&icons::LAYERS, 13.5, t.brand)),
                )
                .child(text("Capabilities").font(k.ty.ui_medium).color(t.text)),
        );

    let mut any_cap = false;

    if !tools.is_empty() {
        any_cap = true;
        card = card.child(render_cap_group("Tools", &tools, t.link, k, t));
    }
    if !hooks.is_empty() {
        any_cap = true;
        card = card.child(render_cap_group("Hooks", &hooks, t.spark, k, t));
    }
    if !commands.is_empty() {
        any_cap = true;
        let slash_cmds: Vec<String> = commands
            .iter()
            .map(|c| {
                if c.starts_with('/') {
                    c.clone()
                } else {
                    format!("/{c}")
                }
            })
            .collect();
        card = card.child(render_cap_group("Slash commands", &slash_cmds, t.brand, k, t));
    }
    if !routes.is_empty() {
        any_cap = true;
        card = card.child(render_cap_group("HTTP routes", &routes, t.muted, k, t));
    }
    if !sections.is_empty() {
        any_cap = true;
        card = card.child(render_cap_group("Prompt sections", &sections, t.muted, k, t));
    }
    if !wraps.is_empty() {
        any_cap = true;
        card = card.child(render_cap_group("Wraps", &wraps, t.muted, k, t));
    }

    if let Some(client_mod) = client_ui {
        any_cap = true;
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(9.0)
                .gap(4.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.link.alpha(0.35))
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::GLOBE, 13.5, t.link))
                        .child(
                            text("Custom browser UI")
                                .font(k.ty.small_medium)
                                .color(t.link),
                        ),
                )
                .child(wrapped_text(
                    format!(
                        "Ships a web client module ({client_mod}). Open Pi Pocket in a browser to use its custom panel."
                    ),
                    k.ty.small,
                    t.muted,
                )),
        );
    }

    if !any_cap {
        card = card.child(wrapped_text(
            if m.enabled {
                "No tools, hooks, commands, or routes registered."
            } else {
                "Enable this extension to register its tools, hooks, and routes."
            },
            k.ty.small,
            t.muted,
        ));
    }

    card
}

fn render_cap_group(
    heading: &str,
    items: &[String],
    pill_fg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut chips = row().w_full().gap(5.0).flex_wrap().items_center();
    for item in items {
        chips = chips.child(
            el().px(7.0)
                .py(2.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .fluid()
                .child(text(item).font(k.ty.mono).color(pill_fg).truncate()),
        );
    }

    col()
        .w_full()
        .gap(5.0)
        .child(
            text(format!("{heading} ({})", items.len()))
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(chips)
}

// ---------------------------------------------------------------------------
// Tab 1: Discover — Community Gallery
// ---------------------------------------------------------------------------

fn render_discover_tab(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let address_label = s
        .app
        .gallery_index
        .as_ref()
        .map(|g| g.address.as_str())
        .filter(|a| !a.is_empty())
        .unwrap_or("Community gallery");

    let top_bar = row()
        .key("ext-discover-topbar")
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            col()
                .key("ext-discover-search-wrap")
                .grow(1.0)
                .min_w(0.0)
                .child(
                    TextInput::new(&s.ext_search_edit)
                        .placeholder("Search community extensions & themes…")
                        .width(None)
                        .on_edit(|st: &mut DesktopState| &mut st.ext_search_edit)
                        .build(k),
                ),
        )
        .child(
            row()
                .max_w(280.0)
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::GLOBE, 13.5, t.muted))
                .child(text("Index:").font(k.ty.small).color(t.faint))
                .child(text(address_label).font(k.ty.mono).color(t.muted).truncate()),
        );

    let list_body = match s.app.gallery_index.as_ref() {
        None => col()
            .w_full()
            .py(48.0)
            .center()
            .gap(10.0)
            .child(
                text("Gallery index not loaded yet")
                    .font(k.ty.ui_medium)
                    .color(t.muted),
            )
            .child(secondary_button(
                "gal-discover-load",
                "Load gallery",
                k,
                t,
                |st| {
                    st.dispatch(AppAction::LoadGallery { refresh: false });
                },
            )),
        Some(index) => render_discover_cards(s, index, k, t),
    };

    col()
        .key("ext-discover-tab")
        .w_full()
        .h(540.0)
        .shrink()
        .min_h(0.0)
        .child(top_bar)
        .child(
            col()
                .key("ext-discover-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list_body)
                .scroll_bar(k),
        )
}

fn render_discover_cards(
    s: &DesktopState,
    index: &GalleryIndexResponse,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut inner = col().w_full().padding(14.0).gap(10.0);

    if let Some(err) = index.error.as_deref().filter(|e| !e.trim().is_empty()) {
        inner = inner.child(
            col()
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(text("Gallery error").font(k.ty.small_medium).color(t.err))
                .child(wrapped_text(err, k.ty.small, t.err)),
        );
    }

    let needle = s.ext_search_edit.text.trim().to_ascii_lowercase();
    let entries: Vec<&GalleryEntry> = index
        .entries
        .iter()
        .filter(|e| {
            if needle.is_empty() {
                return true;
            }
            e.name.to_ascii_lowercase().contains(&needle)
                || e.title.to_ascii_lowercase().contains(&needle)
                || e.description.to_ascii_lowercase().contains(&needle)
                || e.kind.to_ascii_lowercase().contains(&needle)
                || e.tags
                    .iter()
                    .any(|tag| tag.to_ascii_lowercase().contains(&needle))
        })
        .collect();

    if entries.is_empty() {
        inner = inner.child(
            col().w_full().py(36.0).center().child(
                text(if index.entries.is_empty() {
                    "No gallery entries found."
                } else {
                    "No gallery entries match your search."
                })
                .font(k.ty.small)
                .color(t.muted),
            ),
        );
        return inner;
    }

    for entry in entries {
        let is_installed = entry.installed.is_some()
            || index
                .installed
                .iter()
                .any(|item| item.name == entry.name && item.kind == entry.kind);
        inner = inner.child(render_gallery_entry_card(s, entry, is_installed, k, t));
    }

    inner
}

fn render_gallery_entry_card(
    s: &DesktopState,
    entry: &GalleryEntry,
    is_installed: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let display_title = if entry.title.trim().is_empty() {
        entry.name.as_str()
    } else {
        entry.title.as_str()
    };
    let is_theme = entry.kind.eq_ignore_ascii_case("theme");

    let mut meta_badges = row()
        .gap(5.0)
        .items_center()
        .flex_wrap()
        .child(badge_pill(
            if is_theme { "theme" } else { "extension" },
            if is_theme { t.spark } else { t.link },
            t.well,
            k,
            t,
        ));
    if !entry.version.trim().is_empty() {
        meta_badges = meta_badges.child(badge_pill(
            &format!("v{}", entry.version),
            t.muted,
            t.well,
            k,
            t,
        ));
    }
    for tag in entry.tags.iter().take(6) {
        meta_badges = meta_badges.child(badge_pill(tag, t.faint, t.well, k, t));
    }

    // Action buttons
    let actions = if is_installed {
        let name_un = entry.name.clone();
        row()
            .gap(6.0)
            .items_center()
            .child(badge_pill_icon(
                &icons::CHECK,
                12.5,
                "Installed",
                t.ok,
                t.ok_soft,
                k,
                t,
            ))
            .child(danger_icon_button(
                format!("gal-uninstall-{}-{}", entry.kind, entry.name),
                &icons::TRASH,
                13.0,
                "Uninstall",
                k,
                t,
                move |st: &mut DesktopState| {
                    st.dispatch(AppAction::GalleryUninstall(name_un.clone()));
                },
            ))
    } else {
        let name_off = entry.name.clone();
        let pin_off = entry.pin.clone();
        let mut btn_row = row().gap(6.0).items_center().child(secondary_button(
            format!("gal-install-off-{}-{}", entry.kind, entry.name),
            if is_theme {
                "Install theme"
            } else {
                "Install turned off"
            },
            k,
            t,
            move |st| {
                st.dispatch(AppAction::GalleryInstall {
                    name: name_off.clone(),
                    pin: pin_off.clone(),
                    enable_file: None,
                });
            },
        ));
        if !is_theme {
            let name_on = entry.name.clone();
            let pin_on = entry.pin.clone();
            let enable_file = format!("{}.ts", entry.name);
            btn_row = btn_row.child(primary_icon_button(
                format!("gal-install-on-{}-{}", entry.kind, entry.name),
                &icons::PLUS,
                13.5,
                "Install & turn on",
                k,
                t,
                move |st| {
                    st.dispatch(AppAction::GalleryInstall {
                        name: name_on.clone(),
                        pin: pin_on.clone(),
                        enable_file: Some(enable_file.clone()),
                    });
                },
            ));
        }
        btn_row
    };

    let mut card = col()
        .key(format!("gal-entry-{}-{}", entry.kind, entry.name))
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(8.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .items_start()
                .justify_between()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            row()
                                .w_full()
                                .min_w(0.0)
                                .gap(8.0)
                                .items_center()
                                .child(
                                    text(display_title)
                                        .font(k.ty.ui_medium)
                                        .color(t.text)
                                        .truncate(),
                                )
                                .child(
                                    text(&entry.name)
                                        .font(k.ty.mono)
                                        .color(t.faint)
                                        .truncate(),
                                ),
                        )
                        .child(meta_badges),
                )
                .child(actions),
        );

    if !entry.description.trim().is_empty() {
        card = card.child(wrapped_text(&entry.description, k.ty.small, t.body));
    }

    if let Some(reach_el) = render_reach_badges(s.app.gallery_reach.get(&entry.name), is_theme, k, t)
    {
        card = card.child(reach_el);
    }

    card
}

fn render_reach_badges(
    reach: Option<&Value>,
    is_theme: bool,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let reach = reach?;

    if let Some(err) = reach.get("error").and_then(Value::as_str) {
        return Some(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(badge_pill(
                    &format!("Reach scan: {err}"),
                    t.warn,
                    t.warn_soft,
                    k,
                    t,
                )),
        );
    }

    if is_theme && reach.get("palette").is_some() {
        return Some(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(badge_pill("Static theme palette", t.ok, t.ok_soft, k, t)),
        );
    }

    let scanned = reach.get("scanned").unwrap_or(reach);
    let network = string_vec(scanned.get("network"));
    let keys = string_vec(scanned.get("keys"));
    let programs = string_vec(scanned.get("programs"));
    let files = string_vec(scanned.get("files"));

    let mut badges = row().w_full().gap(6.0).flex_wrap().items_center();
    if network.is_empty() && keys.is_empty() && programs.is_empty() && files.is_empty() {
        badges = badges.child(badge_pill_icon(
            &icons::SHIELD,
            12.0,
            "No external reach detected",
            t.ok,
            t.ok_soft,
            k,
            t,
        ));
    } else {
        if !network.is_empty() {
            badges = badges.child(badge_pill(
                &format_reach_badge("Network", &network),
                t.link,
                t.well,
                k,
                t,
            ));
        }
        if !keys.is_empty() {
            badges = badges.child(badge_pill(
                &format_reach_badge("Keys", &keys),
                t.warn,
                t.warn_soft,
                k,
                t,
            ));
        }
        if !programs.is_empty() {
            badges = badges.child(badge_pill(
                &format_reach_badge("Programs", &programs),
                t.warn,
                t.warn_soft,
                k,
                t,
            ));
        }
        if !files.is_empty() {
            badges = badges.child(badge_pill(
                &format_reach_badge("Files", &files),
                t.muted,
                t.well,
                k,
                t,
            ));
        }
    }

    Some(badges)
}

fn string_vec(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn format_reach_badge(label: &str, items: &[String]) -> String {
    let preview: Vec<&str> = items.iter().take(2).map(String::as_str).collect();
    if items.len() <= 2 {
        format!("{label} ({}): {}", items.len(), preview.join(", "))
    } else {
        format!(
            "{label} ({}): {}, +{}",
            items.len(),
            preview.join(", "),
            items.len() - 2
        )
    }
}

// ---------------------------------------------------------------------------
// Tab 2: Updates & Diff Preview
// ---------------------------------------------------------------------------

fn render_updates_tab(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let updatable: Vec<&GalleryInstalledItem> = s
        .app
        .gallery_index
        .as_ref()
        .map(|g| {
            g.installed
                .iter()
                .filter(|item| item.update.is_some())
                .collect()
        })
        .unwrap_or_default();

    let mut inner = col().w_full().padding(14.0).gap(12.0);

    if updatable.is_empty() {
        inner = inner.child(
            col()
                .w_full()
                .py(56.0)
                .center()
                .gap(10.0)
                .child(
                    text("All installed gallery items are up to date")
                        .font(k.ty.ui_medium)
                        .color(t.text),
                )
                .child(
                    text("Refresh the gallery index to check for newer commits or versions.")
                        .font(k.ty.small)
                        .color(t.muted),
                )
                .child(secondary_icon_button(
                    "gal-updates-refresh",
                    &icons::RELOAD,
                    13.5,
                    "Check for updates",
                    k,
                    t,
                    |st| {
                        st.dispatch(AppAction::LoadGallery { refresh: true });
                    },
                )),
        );
    } else {
        for item in &updatable {
            let matching_preview = s
                .app
                .gallery_update_preview
                .as_ref()
                .filter(|p| p.name == item.name);
            inner = inner.child(render_update_item_card(item, matching_preview, k, t));
        }
    }

    // If a preview is open for an item not currently in `updatable`, still render it cleanly.
    if let Some(preview) = s.app.gallery_update_preview.as_ref()
        && !updatable.iter().any(|item| item.name == preview.name)
    {
        inner = inner.child(render_update_diff_panel(preview, k, t));
    }

    col()
        .key("ext-updates-tab")
        .w_full()
        .h(540.0)
        .shrink()
        .min_h(0.0)
        .py(10.0)
        .child(
            col()
                .key("ext-updates-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(inner)
                .scroll_bar(k),
        )
}

fn render_update_item_card(
    item: &GalleryInstalledItem,
    preview: Option<&GalleryUpdatePreview>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let display_title = if item.title.trim().is_empty() {
        item.name.as_str()
    } else {
        item.title.as_str()
    };

    let next_version = item
        .update
        .as_ref()
        .and_then(|u| u.get("version").and_then(Value::as_str))
        .unwrap_or("latest");
    let version_pill = {
        let mut pill = row()
            .px(7.0)
            .py(2.0)
            .gap(4.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.warn_soft);
        if !item.version.trim().is_empty() {
            pill = pill.child(text(&item.version).font(k.ty.small_medium).color(t.warn));
        }
        pill.child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.warn))
            .child(text(next_version).font(k.ty.small_medium).color(t.warn))
    };
    let update_pin = preview
        .and_then(|p| p.to.get("pin").and_then(Value::as_str))
        .or_else(|| {
            item.update
                .as_ref()
                .and_then(|u| u.get("pin").and_then(Value::as_str))
        })
        .unwrap_or("")
        .to_string();
    let update_enabled = preview
        .map(|p| p.enabled)
        .or(item.enabled)
        .unwrap_or(false);

    let name_preview = item.name.clone();
    let name_apply = item.name.clone();
    let pin_apply = update_pin.clone();

    let mut card = col()
        .key(format!("gal-update-card-{}", item.name))
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(10.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .items_center()
                .justify_between()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            row()
                                .gap(8.0)
                                .items_center()
                                .child(
                                    text(display_title)
                                        .font(k.ty.ui_medium)
                                        .color(t.text)
                                        .truncate(),
                                )
                                .child(badge_pill(&item.kind, t.link, t.well, k, t))
                                .child(version_pill),
                        )
                        .child(
                            row()
                                .gap(6.0)
                                .items_center()
                                .child(text(&item.name).font(k.ty.mono).color(t.faint).truncate())
                                .child(badge_pill(
                                    if update_enabled { "On" } else { "Off" },
                                    if update_enabled { t.ok } else { t.muted },
                                    if update_enabled { t.ok_soft } else { t.well },
                                    k,
                                    t,
                                )),
                        ),
                )
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(secondary_icon_button(
                            format!("gal-preview-{}", item.name),
                            &icons::DIFF,
                            13.0,
                            "Preview diff",
                            k,
                            t,
                            move |st| {
                                st.dispatch(AppAction::GalleryPreviewUpdate(name_preview.clone()));
                            },
                        ))
                        .child(primary_icon_button(
                            format!("gal-apply-{}", item.name),
                            &icons::CHECK,
                            13.0,
                            "Apply update",
                            k,
                            t,
                            move |st| {
                                st.app.gallery_update_preview = None;
                                st.dispatch(AppAction::GalleryApplyUpdate {
                                    name: name_apply.clone(),
                                    pin: pin_apply.clone(),
                                    enabled: update_enabled,
                                });
                            },
                        )),
                ),
        );

    if let Some(revoked) = item.revoked.as_deref().filter(|r| !r.trim().is_empty()) {
        card = card.child(
            col()
                .w_full()
                .padding(8.0)
                .gap(3.0)
                .radius(t.r_row)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    text("Installed version revoked")
                        .font(k.ty.small_medium)
                        .color(t.err),
                )
                .child(wrapped_text(revoked, k.ty.small, t.err)),
        );
    }

    if let Some(prev) = preview {
        card = card.child(render_update_diff_panel(prev, k, t));
    }

    card
}

fn render_update_diff_panel(
    preview: &GalleryUpdatePreview,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    const MAX_DIFF_LINES: usize = 350;
    let total_lines = preview.diff.lines().count();
    let mut lines_col = col().w_full().padding(8.0).gap(1.0);

    if preview.diff.trim().is_empty() {
        lines_col = lines_col.child(
            text("No textual diff changes to display.")
                .font(k.ty.mono)
                .color(t.muted),
        );
    } else {
        for (idx, line) in preview.diff.lines().take(MAX_DIFF_LINES).enumerate() {
            let (fg, bg) = if line.starts_with("+++") || line.starts_with("---") {
                (t.muted, Color::TRANSPARENT)
            } else if line.starts_with("@@") {
                (t.link, t.link.alpha(0.10))
            } else if line.starts_with('+') {
                (t.ok, t.ok.alpha(0.11))
            } else if line.starts_with('-') {
                (t.err, t.err.alpha(0.11))
            } else {
                (t.body, Color::TRANSPARENT)
            };

            lines_col = lines_col.child(
                col()
                    .key(format!("gal-diff-line-{}-{idx}", preview.name))
                    .w_full()
                    .min_w(0.0)
                    .px(6.0)
                    .py(1.0)
                    .radius(3.0)
                    .fill(bg)
                    .child(text(line).font(k.ty.mono).color(fg).wrap()),
            );
        }
        if total_lines > MAX_DIFF_LINES {
            lines_col = lines_col.child(
                text(format!(
                    "… {} more diff lines omitted",
                    total_lines - MAX_DIFF_LINES
                ))
                .font(k.ty.small)
                .color(t.faint)
                .px(6.0)
                .pt(6.0),
            );
        }
    }

    let to_version = preview
        .to
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("latest");
    let pin = preview
        .to
        .get("pin")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let name_apply = preview.name.clone();
    let enabled = preview.enabled;

    col()
        .key(format!("gal-diff-panel-{}", preview.name))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .padding(11.0)
        .radius(10.0)
        .fill(t.well)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::DIFF, 13.5, t.link))
                        .child(
                            text(format!("Update diff · {}", preview.name))
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.muted))
                        .child(
                            text(to_version)
                                .font(k.ty.mono)
                                .color(t.warn),
                        ),
                )
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(secondary_button(
                            format!("gal-preview-close-{}", preview.name),
                            "Hide diff",
                            k,
                            t,
                            |st| {
                                st.app.gallery_update_preview = None;
                            },
                        ))
                        .child(primary_icon_button(
                            format!("gal-preview-apply-{}", preview.name),
                            &icons::CHECK,
                            13.0,
                            "Apply update",
                            k,
                            t,
                            move |st| {
                                st.app.gallery_update_preview = None;
                                st.dispatch(AppAction::GalleryApplyUpdate {
                                    name: name_apply.clone(),
                                    pin: pin.clone(),
                                    enabled,
                                });
                            },
                        )),
                ),
        )
        .child(
            col()
                .key(format!("gal-diff-scroll-{}", preview.name))
                .w_full()
                .h(220.0)
                .min_h(0.0)
                .radius(t.r_row)
                .fill(t.desk)
                .border(1.0, t.hair)
                .scroll(ScrollSpec::default())
                .child(lines_col)
                .scroll_bar(k),
        )
}

// ---------------------------------------------------------------------------
// Helpers & Shared Primitives
// ---------------------------------------------------------------------------

fn is_drop_in(m: &ExtensionModuleRow) -> bool {
    let src = m.source.trim();
    src.eq_ignore_ascii_case("drop-in")
        || src.eq_ignore_ascii_case("dropin")
        || src.eq_ignore_ascii_case("gallery")
}

fn resolve_selected_file<'a>(s: &'a DesktopState, ext: &'a ExtensionsResponse) -> Option<&'a str> {
    if let Some(sel) = s.app.selected_extension_file.as_deref()
        && ext.modules.iter().any(|m| m.file == sel)
    {
        return Some(sel);
    }
    ext.modules.first().map(|m| m.file.as_str())
}

fn wrapped_text(content: impl Into<String>, font: TextStyle, color: Color) -> El {
    let s: String = content.into();
    col()
        .w_full()
        .min_w(0.0)
        .child(text(s).font(font).color(color).wrap())
}

fn badge_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

fn badge_pill_icon(
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .px(7.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_pill)
        .fill(bg)
        .fluid()
        .child(icons::svg(icon, icon_size, fg))
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

fn icon_badge_pill(
    icon: &'static Icon,
    icon_size: f32,
    fg: Color,
    bg: Color,
    t: &PocketTokens,
) -> El {
    el().px(6.0)
        .py(3.0)
        .center()
        .radius(t.r_pill)
        .fill(bg)
        .child(icons::svg(icon, icon_size, fg))
}

fn primary_button(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(12.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.brand_ink))
}

fn primary_icon_button(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(12.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.brand_ink))
        .child(text(label).font(k.ty.small_medium).color(t.brand_ink))
}

fn secondary_button(
    key: impl Into<String>,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(11.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

fn secondary_icon_button(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(11.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.muted))
        .child(text(label).font(k.ty.small_medium).color(t.text))
}

fn danger_icon_button(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    row()
        .key(key.into())
        .px(10.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .hover_fill(t.err.alpha(0.22))
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(on_press)
        .child(icons::svg(icon, icon_size, t.err))
        .child(text(label).font(k.ty.small_medium).color(t.err))
}
