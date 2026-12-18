mod palettes;
mod themes;
mod toggles;

use pp_state::{
    PALETTES, ThemeLook,
};
use rune::{Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, ScrollBar};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{push_modal, modal_header_with_icon, close_active_modal, badge_pill};
use self::palettes::render_palette_grid;
pub(crate) use self::palettes::launcher_swatch;
pub(crate) use self::themes::ThemeUiState;
use self::toggles::render_layout_controls;

// ---------------------------------------------------------------------------
// Appearance & Themes Modal
// ---------------------------------------------------------------------------

pub(crate) fn push_appearance(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let is_desktop_theme = s.theme_id == "desktop";
    let desktop_name = s
        .app
        .desktop_theme
        .as_ref()
        .map(|dt| dt.name.as_str())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or("System colors.toml");
    let subtitle = if is_desktop_theme {
        format!("Desktop ({desktop_name}) · {} look", s.app.look.label())
    } else {
        format!("{} · {} look", s.app.active_palette().name, s.app.look.label())
    };
    let header = modal_header_with_icon(
        &icons::PALETTE,
        "Appearance & Layout",
        Some(&subtitle),
        k,
        t,
        close_active_modal,
    );

    // 1. Look selector cards (Pocket vs Lantern)
    let mut look_row = row().w_full().gap(10.0);
    for &look in ThemeLook::ALL {
        let active = s.app.look == look;
        look_row = look_row.child(
            col()
                .key(format!("look-card-{}", look.id()))
                .grow(1.0)
                .min_w(0.0)
                .padding(12.0)
                .gap(4.0)
                .radius(t.r_card)
                .fill(if active { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if active {
                        t.brand.alpha(0.55)
                    } else {
                        t.hair
                    },
                )
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.app.look = look;
                    st.save_prefs();
                })
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(look.label())
                                .font(k.ty.ui_medium)
                                .color(if active { t.brand } else { t.text }),
                        )
                        .child(if active {
                            badge_pill("Active", t.brand, t.brand.alpha(0.18), k, t)
                        } else {
                            el()
                        }),
                )
                .child(
                    text(look.description())
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap(),
                ),
        );
    }

    let palette_grid = render_palette_grid(s, is_desktop_theme, desktop_name, k, t);
    let (density_ctrl, width_ctrl, thinking_ctrl, font_size_row, tabs_toggle, fold_toggle) =
        render_layout_controls(s, k, t);

    let body = col()
        .w_full()
        .padding(16.0)
        .gap(16.0)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(text("LOOK").font(k.ty.small_medium).color(t.faint))
                .child(look_row),
        )
        .children(self::themes::render_server_themes(s, k, t))
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(format!("PALETTES ({})", PALETTES.len()))
                                .font(k.ty.small_medium)
                                .color(t.faint),
                        )
                        .child(
                            text("Hover any palette to preview live")
                                .font(k.ty.small)
                                .color(t.faint),
                        ),
                )
                .child(palette_grid),
        )
        .child(
            col()
                .w_full()
                .gap(10.0)
                .pt(4.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text("LAYOUT & READING")
                        .font(k.ty.small_medium)
                        .color(t.faint),
                )
                .child(density_ctrl)
                .child(width_ctrl)
                .child(thinking_ctrl)
                .child(font_size_row)
                .child(tabs_toggle)
                .child(fold_toggle),
        );

    let card = col()
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("appearance-scroll")
                .w_full()
                .h(540.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .scroll_bar(k),
        );

    push_modal(
        overlays,
        "appearance",
        660.0,
        680.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

