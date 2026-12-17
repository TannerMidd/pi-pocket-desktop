mod capabilities;
mod discover;
mod inspector;
mod installed;
mod settings_form;
mod updates;
mod widgets;

use pp_state::AppAction;
use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use self::widgets::{badge_pill, secondary_icon_button};
use self::discover::render_discover_tab;
use self::installed::render_installed_tab;
use self::updates::render_updates_tab;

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

