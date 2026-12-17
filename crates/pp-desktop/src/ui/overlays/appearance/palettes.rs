use pp_state::{
    PALETTES, Palette, PaletteDef,
};
use rune::{Color, Cursor, El, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::super::widgets::badge_pill;

pub(super) fn render_palette_grid(
    s: &DesktopState,
    is_desktop_theme: bool,
    desktop_name: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    // 2. Omarchy Follow Desktop card + 14 static Palette cards
    let desktop_swatches = if let Some(dt) = s.app.desktop_theme.as_ref() {
        let pal = Palette::from_desktop_theme(&dt.name, &dt.colors);
        row()
            .gap(4.0)
            .items_center()
            .px(6.0)
            .py(4.0)
            .radius(t.r_row)
            .fill(color_u32(pal.bg_dark))
            .border(1.0, t.hair)
            .child(swatch_dot(color_u32(pal.bg), t.hair))
            .child(swatch_dot(color_u32(pal.bg_light), t.hair))
            .child(swatch_dot(color_u32(pal.brand), Color::TRANSPARENT))
            .child(swatch_dot(color_u32(pal.accent), Color::TRANSPARENT))
    } else {
        row()
            .gap(4.0)
            .items_center()
            .px(6.0)
            .py(4.0)
            .radius(t.r_row)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(swatch_dot(t.pane, t.hair))
            .child(swatch_dot(t.card_raised, t.hair))
            .child(swatch_dot(t.brand, Color::TRANSPARENT))
            .child(swatch_dot(t.link, Color::TRANSPARENT))
    };

    let desktop_card = row()
        .key("pal-card-desktop-omarchy")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_card)
        .fill(if is_desktop_theme {
            t.brand_soft
        } else {
            t.card
        })
        .border(
            1.0,
            if is_desktop_theme {
                t.brand
            } else {
                t.hair_strong
            },
        )
        .hover_fill(if is_desktop_theme {
            t.brand_soft
        } else {
            k.c.hover
        })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(|st: &mut DesktopState| {
            st.select_theme_id("desktop");
            st.save_prefs();
            st.send_command(BackendCommand::LoadDesktopTheme);
            st.send_command(BackendCommand::SetDesktopThemePolling { enabled: true });
        })
        .child(desktop_swatches)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Follow Desktop (Omarchy)")
                        .font(k.ty.ui_medium)
                        .color(if is_desktop_theme { t.brand } else { t.text })
                        .truncate(),
                )
                .child(
                    text(format!("Live sync · {desktop_name}"))
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(if is_desktop_theme {
            badge_pill("Active", t.brand, t.brand.alpha(0.18), k, t)
        } else {
            badge_pill("Live", t.link, t.well, k, t)
        });

    let mut palette_grid = col().w_full().gap(8.0).child(desktop_card);
    for chunk in PALETTES.chunks(2).enumerate() {
        let (row_idx, pair) = chunk;
        let mut grid_row = row().key(format!("pal-row-{row_idx}")).w_full().gap(8.0);
        for (offset, pal) in pair.iter().enumerate() {
            let idx = row_idx * 2 + offset;
            let selected = !is_desktop_theme && s.app.palette_index == idx;
            let previewed = s.app.preview_palette_index == Some(idx);
            grid_row = grid_row.child(render_palette_card(idx, pal, selected, previewed, k, t));
        }
        if pair.len() == 1 {
            grid_row = grid_row.child(el().grow(1.0).min_w(0.0));
        }
        palette_grid = palette_grid.child(grid_row);
    }

    palette_grid
}

fn render_palette_card(
    idx: usize,
    pal: &PaletteDef,
    selected: bool,
    previewed: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let pal_id = pal.id;
    let swatches = row()
        .gap(4.0)
        .items_center()
        .px(6.0)
        .py(4.0)
        .radius(t.r_row)
        .fill(color_u32(pal.bg_dark))
        .border(1.0, t.hair)
        .child(swatch_dot(color_u32(pal.bg), t.hair))
        .child(swatch_dot(color_u32(pal.bg_light), t.hair))
        .child(swatch_dot(color_u32(pal.brand), Color::TRANSPARENT))
        .child(swatch_dot(color_u32(pal.accent), Color::TRANSPARENT));

    let border_col = if selected {
        t.brand
    } else if previewed {
        t.link
    } else {
        t.hair
    };

    row()
        .key(format!("pal-card-{}", pal.id))
        .grow(1.0)
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_card)
        .fill(if selected { t.brand_soft } else { t.card })
        .border(1.0, border_col)
        .hover_fill(if selected { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            st.select_theme_id(pal_id);
            st.save_prefs();
        })
        .on_hover_change(move |st: &mut DesktopState, inside: bool, _tx: &mut Tx| {
            if inside {
                st.app.preview_palette_index = Some(idx);
            } else if st.app.preview_palette_index == Some(idx) {
                st.app.preview_palette_index = None;
            }
        })
        .child(swatches)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(pal.name)
                        .font(k.ty.small_medium)
                        .color(if selected { t.brand } else { t.text })
                        .truncate(),
                )
                .child(
                    text(if pal.is_light { "Light" } else { "Dark" })
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        )
        .child(if selected {
            icons::svg(&icons::CHECK, 14.0, t.brand)
        } else {
            el()
        })
}

fn swatch_dot(fill: Color, border: Color) -> El {
    el().size(12.0, 12.0)
        .radius(3.0)
        .fill(fill)
        .border(1.0, border)
}

