use pp_state::{
    LauncherItem,
    LauncherItemKind, palette_at,
    query_launcher,
};
use rune::{Color, Cursor, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;

use super::widgets::{push_modal, badge_pill};
use super::{PARITY_LAUNCHER_ACTIONS, localize_shortcut, run_parity_or_named_action};

// ---------------------------------------------------------------------------
// Command Palette / Launcher (Mod+K)
// ---------------------------------------------------------------------------

pub(super) fn query_launcher_augmented(s: &DesktopState, query: &str) -> Vec<LauncherItem> {
    let mut base = query_launcher(&s.app, query);
    for it in &mut base {
        it.title = localize_shortcut(&it.title);
        it.badge = localize_shortcut(&it.badge);
    }
    let trimmed = query.trim();

    // Only augment action searches (`>`) or unified searches (not `@` sessions or `#` themes)
    if trimmed.starts_with('@') || trimmed.starts_with('#') {
        return base;
    }

    let q = trimmed
        .strip_prefix('>')
        .unwrap_or(trimmed)
        .trim()
        .to_ascii_lowercase();

    let mut extra: Vec<LauncherItem> = Vec::new();
    for spec in PARITY_LAUNCHER_ACTIONS {
        let already = base.iter().any(|it| it.id == format!("action:{}", spec.id));
        if already {
            continue;
        }
        let title = localize_shortcut(spec.title);
        let badge = localize_shortcut(spec.badge);
        let matches = q.is_empty()
            || title.to_ascii_lowercase().contains(&q)
            || spec.title.to_ascii_lowercase().contains(&q)
            || spec.subtitle.to_ascii_lowercase().contains(&q)
            || spec.id.to_ascii_lowercase().contains(&q);
        if matches {
            extra.push(LauncherItem {
                id: format!("action:{}", spec.id),
                title,
                subtitle: spec.subtitle.to_string(),
                badge,
                kind: LauncherItemKind::Action(spec.id),
            });
        }
    }

    if trimmed.starts_with('>') || !q.is_empty() {
        // Put matching parity actions near the top when explicitly searching
        if q.is_empty() {
            base.extend(extra);
        } else {
            extra.extend(base);
            return extra;
        }
    } else {
        base.extend(extra.into_iter().take(6));
    }

    base
}

fn execute_launcher_entry(st: &mut DesktopState, item: &LauncherItem) {
    match item.kind {
        LauncherItemKind::Session(id) => {
            st.close_launcher(false);
            st.select_session(id);
        }
        LauncherItemKind::Theme(palette_idx) => {
            let id = palette_at(palette_idx).id.to_string();
            st.select_theme_id(id);
            st.app.launcher_open = false;
        }
        LauncherItemKind::Look(look) => {
            st.app.look = look;
            st.close_launcher(false);
            st.save_prefs();
        }
        LauncherItemKind::Action(action_id) => {
            st.close_launcher(false);
            run_parity_or_named_action(st, action_id);
        }
    }
}

pub(super) fn push_launcher(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let items = query_launcher_augmented(s, &s.app.launcher_query);
    let visible: Vec<LauncherItem> = items.into_iter().take(24).collect();
    let total_visible = visible.len();
    let selected = if total_visible == 0 {
        0
    } else {
        s.app.launcher_selected.min(total_visible - 1)
    };

    let prefix_pill = |prefix: &'static str, label: &'static str| -> El {
        let active = !prefix.is_empty() && s.app.launcher_query.trim_start().starts_with(prefix);
        row()
            .key(format!("launcher-prefix-{label}"))
            .px(8.0)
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
                let next = if active { "" } else { prefix };
                st.open_launcher(next);
            })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if active { t.brand } else { t.muted }),
            )
    };

    let prefix_row = row()
        .key("launcher-prefixes")
        .w_full()
        .px(14.0)
        .pt(12.0)
        .pb(6.0)
        .gap(6.0)
        .items_center()
        .child(prefix_pill(">", "> Actions"))
        .child(prefix_pill("@", "@ Sessions"))
        .child(prefix_pill("#", "# Themes"))
        .child(el().grow(1.0))
        .child(text(icons::mod_chord("K")).font(k.ty.small.mono()).color(t.faint));

    let search_input = TextInput::new(&s.launcher_edit)
        .placeholder("Search actions (>), sessions (@), or themes (#)…")
        .width(None)
        .large()
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.launcher_edit)
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            st.app.launcher_query = st.launcher_edit.text.clone();
            st.app.launcher_selected = 0;
            st.app.preview_palette_index = None;
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            let list = query_launcher_augmented(st, &st.app.launcher_query);
            if let Some(item) = list.get(st.app.launcher_selected).cloned() {
                execute_launcher_entry(st, &item);
            } else {
                st.close_launcher(false);
            }
        })
        .on_key_preview(|st: &mut DesktopState, ev: &KeyEvent, _tx: &mut Tx| {
            let list = query_launcher_augmented(st, &st.app.launcher_query);
            let len = list.len().min(24);
            match ev.key {
                Key::Down => {
                    if len > 0 {
                        st.app.launcher_selected = (st.app.launcher_selected + 1) % len;
                        sync_launcher_theme_preview(st, &list);
                    }
                    true
                }
                Key::Up => {
                    if len > 0 {
                        st.app.launcher_selected = if st.app.launcher_selected == 0 {
                            len - 1
                        } else {
                            st.app.launcher_selected - 1
                        };
                        sync_launcher_theme_preview(st, &list);
                    }
                    true
                }
                Key::Escape => {
                    st.close_launcher(false);
                    true
                }
                _ => false,
            }
        })
        .build(k);

    let search_wrap = row()
        .w_full()
        .px(14.0)
        .pb(10.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(icons::svg(&icons::SEARCH, 15.0, t.muted))
        .child(el().grow(1.0).min_w(0.0).child(search_input));

    let mut list_inner = col().w_full().padding(8.0).gap(3.0);
    if visible.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(26.0).center().child(
                text("No matching actions, sessions, or themes")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for (idx, item) in visible.iter().enumerate() {
            let is_selected = idx == selected;
            list_inner = list_inner.child(render_launcher_row(idx, item, is_selected, k, t));
        }
    }

    let results = col()
        .key("launcher-results")
        .w_full()
        .h(380.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    let footer = row()
        .key("launcher-footer")
        .w_full()
        .px(14.0)
        .py(8.0)
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text("↑↓ navigate · ↵ select · hover theme to preview · Esc close")
                .font(k.ty.small)
                .color(t.faint),
        )
        .child(
            text(format!("{total_visible} shown"))
                .font(k.ty.small)
                .color(t.faint),
        );

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(prefix_row)
        .child(search_wrap)
        .child(results)
        .child(footer);

    push_modal(overlays, "launcher", 600.0, 560.0, true, t, card, |st| {
        st.close_launcher(false);
    });
}

fn sync_launcher_theme_preview(st: &mut DesktopState, items: &[LauncherItem]) {
    if let Some(item) = items.get(st.app.launcher_selected)
        && let LauncherItemKind::Theme(palette_idx) = item.kind
    {
        st.app.preview_palette_index = Some(palette_idx);
        return;
    }
    st.app.preview_palette_index = None;
}

fn render_launcher_row(
    idx: usize,
    item: &LauncherItem,
    selected: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let leading = match item.kind {
        LauncherItemKind::Theme(palette_idx) => {
            let p = palette_at(palette_idx);
            row()
                .gap(3.0)
                .items_center()
                .px(5.0)
                .py(4.0)
                .radius(t.r_row)
                .fill(color_u32(p.bg))
                .border(1.0, t.hair)
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(color_u32(p.brand)))
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(color_u32(p.accent)))
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(color_u32(p.fg)))
        }
        LauncherItemKind::Look(_) => row()
            .size(22.0, 22.0)
            .center()
            .radius(t.r_row)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(icons::svg(&icons::PALETTE, 13.0, t.brand)),
        LauncherItemKind::Session(_) => el()
            .size(18.0, 18.0)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(t.link)),
        LauncherItemKind::Action(_) => row()
            .size(18.0, 18.0)
            .center()
            .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.muted)),
    };

    let item_cl = item.clone();
    let mut row_el = row()
        .key(format!("launcher-row-{idx}-{}", item.id))
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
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
                t.brand.alpha(0.42)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if selected { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            execute_launcher_entry(st, &item_cl);
        })
        .child(leading)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(&item.title)
                        .font(k.ty.ui_medium)
                        .color(if selected { t.text } else { t.body })
                        .truncate(),
                )
                .child(
                    text(&item.subtitle)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(badge_pill(
            &item.badge,
            if selected { t.brand } else { t.muted },
            if selected {
                t.brand.alpha(0.18)
            } else {
                t.card
            },
            k,
            t,
        ));

    if let LauncherItemKind::Theme(palette_idx) = item.kind {
        row_el = row_el.on_hover_change(move |st: &mut DesktopState, inside: bool, _tx: &mut Tx| {
            if inside {
                st.app.preview_palette_index = Some(palette_idx);
                st.app.launcher_selected = idx;
            } else if st.app.preview_palette_index == Some(palette_idx) {
                st.app.preview_palette_index = None;
            }
        });
    }

    row_el
}

