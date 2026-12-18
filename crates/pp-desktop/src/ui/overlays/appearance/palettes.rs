//! The Colors grid of Appearance, as the web `ThemeCard` (`web/sheets/appearance.js:46-90`) draws
//! it: each card is a tiny desktop in the palette's own colors (`style.css:18499-18636`).

use pp_state::{PALETTES, Palette, PaletteDef, palette_by_id, server_palette, server_palette_ids};
use rune::{Color, Cursor, El, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::worker::BackendCommand;

/// The narrowest card: the web grid is `repeat(auto-fill, minmax(130px, 1fr))` (`.theme-grid`,
/// `style.css:18493-18497`).
const CARD_MIN_W: f32 = 130.0;

/// The palette tokens a card paints with (`themeVars`).
#[derive(Clone, Copy)]
struct CardColors {
    bg: u32,
    bg_darker: u32,
    fg: u32,
    fg_bright: u32,
    accent: u32,
    /// `--o-red`, `--o-yellow`, `--o-green`, `--o-cyan`, `--o-blue`, `--o-magenta` (`.tc-dots`).
    dots: [u32; 6],
}

impl From<&PaletteDef> for CardColors {
    fn from(p: &PaletteDef) -> Self {
        Self {
            bg: p.bg,
            bg_darker: p.bg_darker,
            fg: p.fg,
            fg_bright: p.fg_bright,
            accent: p.accent,
            dots: palette_dots(p),
        }
    }
}

impl From<&Palette> for CardColors {
    fn from(p: &Palette) -> Self {
        Self {
            bg: p.bg,
            bg_darker: p.bg_darker,
            fg: p.fg,
            fg_bright: p.fg_bright,
            accent: p.accent,
            dots: [p.red, p.yellow, p.green, p.cyan, p.blue, p.magenta],
        }
    }
}

/// The six dots of a palette card, red to magenta (`web/sheets/appearance.js:54`).
pub(crate) fn palette_dots(p: &PaletteDef) -> [u32; 6] {
    [p.red, p.yellow, p.green, p.cyan, p.blue, p.magenta]
}

/// `color-mix(in srgb, fg share%, bg)`: a translucent `fg` over `bg`, as the browser paints it.
fn over(bg: u32, fg: u32, share: f32) -> Color {
    let ch = |c: u32, shift: u32| ((c >> shift) & 0xff) as f32;
    let one = |shift: u32| {
        (ch(bg, shift) * (1.0 - share) + ch(fg, shift) * share)
            .round()
            .clamp(0.0, 255.0) as u32
    };
    color_u32((one(16) << 16) | (one(8) << 8) | one(0))
}

/// `.tc-desk`: two windows on the palette's darkest ground; the right one is lit by the accent.
fn mini_desk(c: CardColors) -> El {
    let bar = |frac: f32| {
        el().h(4.0)
            .w_frac(frac)
            .radius(2.0)
            .fill(over(c.bg, c.fg, 0.4))
    };
    let window = |lit: bool| {
        col()
            .h_full()
            .padding(6.0)
            .gap(4.0)
            .radius(5.0)
            .fill(color_u32(c.bg))
            .border(
                1.0,
                if lit {
                    color_u32(c.accent)
                } else {
                    over(c.bg, c.fg, 0.13)
                },
            )
            .child(bar(0.8))
            .child(bar(0.55))
            .child(el().grow(1.0))
            .child(
                el().h(8.0)
                    .w_frac(0.3)
                    .radius(3.0)
                    .self_end()
                    .fill(color_u32(c.accent)),
            )
    };
    row()
        .w_full()
        .h(62.0)
        .padding(6.0)
        .gap(5.0)
        .radius(9.0)
        .fill(color_u32(c.bg_darker))
        .child(window(false).w_frac(0.34))
        .child(window(true).grow(1.0).min_w(0.0))
}

/// `.tc-dots`: 10 pt squares, 3 pt corners, 4 pt apart.
fn dot_row(dots: [u32; 6]) -> El {
    let mut r = row().gap(4.0).items_center();
    for dot in dots {
        r = r.child(el().size(10.0, 10.0).radius(3.0).fill(color_u32(dot)));
    }
    r
}

/// `.tc-name`, with `<small>light</small>` for a light palette.
fn card_name(name: &str, light: bool, c: CardColors, k: &Kit) -> El {
    let mut r = row()
        .w_full()
        .min_w(0.0)
        .gap(5.0)
        .items_center()
        .child(
            text(name.to_string())
                .font(k.ty.ui_medium)
                .color(color_u32(c.fg_bright))
                .truncate(),
        );
    if light {
        r = r.child(
            text("light")
                .font(k.ty.small)
                .color(over(c.bg, c.fg_bright, 0.6)),
        );
    }
    r
}

/// The frame of a card: `.theme-card` (the palette ground and text, a hairline of its own text
/// color, the accent on hover) and `.theme-card.on` (the accent border and a ring 2 pt out).
fn card_frame(key: String, on: bool, previewed: bool, c: CardColors, t: &PocketTokens) -> El {
    let accent = color_u32(c.accent);
    let frame = col()
        .key(key)
        .pt(8.0)
        .px(8.0)
        .pb(10.0)
        .gap(8.0)
        .radius(t.r_window)
        .fill(color_u32(c.bg))
        .border(
            1.0,
            if on || previewed {
                accent
            } else {
                over(c.bg, c.fg, 0.17)
            },
        )
        .hover_border(accent)
        .cursor(Cursor::Pointer)
        .role("button")
        .hit();
    if on { frame.outline(2.0, 2.0, accent) } else { frame }
}

pub(super) fn render_palette_grid(
    s: &DesktopState,
    is_desktop_theme: bool,
    _desktop_name: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    // The desktop card spans the row (`.theme-desktop`). Without a desktop theme, it shows the
    // fallback palette, as the web `paletteOf("desktop")` does.
    let desktop_palette = s
        .app
        .desktop_theme
        .as_ref()
        .map(|dt| Palette::from_desktop_theme(&dt.name, &dt.colors))
        .unwrap_or_else(|| {
            Palette::from(
                palette_by_id("tokyo-night")
                    .map(|(_, p)| p)
                    .unwrap_or(&PALETTES[0]),
            )
        });
    let dc = CardColors::from(&desktop_palette);
    let desktop_card = card_frame(
        "pal-card-desktop-omarchy".to_string(),
        is_desktop_theme,
        false,
        dc,
        t,
    )
    .w_full()
    .label("Follow your Omarchy desktop theme")
    .on_press(|st: &mut DesktopState| {
        st.select_theme_id("desktop");
        st.save_prefs();
        st.send_command(BackendCommand::LoadDesktopTheme);
        st.send_command(BackendCommand::SetDesktopThemePolling { enabled: true });
    })
    .child(
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(
                el().w_frac(0.42)
                    .min_h(70.0)
                    .child(mini_desk(dc).h(70.0)),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(card_name(
                        &format!("Desktop · {}", desktop_palette.name),
                        desktop_palette.is_light,
                        dc,
                        k,
                    ))
                    .child(
                        text("Follows your Omarchy theme.")
                            .font(k.ty.small)
                            .color(over(dc.bg, dc.fg, 0.75)),
                    )
                    .child(dot_row(dc.dots)),
            ),
    );

    let mut cards = el()
        .key("pal-grid")
        .w_full()
        .auto_fill_columns(CARD_MIN_W)
        .gap(10.0);
    for (idx, pal) in PALETTES.iter().enumerate() {
        let selected = !is_desktop_theme && s.app.palette_index == idx;
        let previewed = s.app.preview_palette_index == Some(idx);
        cards = cards.child(render_palette_card(idx, pal, selected, previewed, k, t));
    }
    // The server's theme folders add their palettes after the app's own (web `folderPaletteIds`,
    // P-051). One the app has built in (Lantern) shows once.
    if let Some(themes) = s.app.server_themes.as_deref() {
        for id in server_palette_ids(themes) {
            if palette_by_id(&id).is_some() {
                continue;
            }
            if let Some(pal) = server_palette(themes, &id, crate::theme_kit::system_light()) {
                let selected = s.theme_id == id;
                cards = cards.child(render_server_palette_card(id, &pal, selected, k, t));
            }
        }
    }

    col().w_full().gap(10.0).child(desktop_card).child(cards)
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
    let c = CardColors::from(pal);
    card_frame(format!("pal-card-{}", pal.id), selected, previewed, c, t)
        .min_w(0.0)
        .label(pal.name)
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
        .child(mini_desk(c))
        .child(card_name(pal.name, pal.is_light, c, k))
        .child(dot_row(c.dots).key(format!("pal-dots-{}", pal.id)))
}

/// A card for a palette of a server theme folder (`<id>`, `<id>@dark`, or `<id>@light`).
fn render_server_palette_card(
    id: String,
    pal: &Palette,
    selected: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let c = CardColors::from(pal);
    let key = format!("pal-card-{id}");
    let card = card_frame(key, selected, false, c, t)
        .min_w(0.0)
        .child(mini_desk(c))
        .child(card_name(&pal.name, pal.is_light, c, k))
        .child(dot_row(c.dots));
    sheet_button(card, pal.name.clone(), false, k, move |st: &mut DesktopState| {
        st.select_theme_id(id.clone());
    })
    .min_w(0.0)
}

/// The launcher's swatch of a palette (`.launcher-item .swatch`, `web/launcher.js:1368-1377`,
/// `style.css:18263-18272`): a 28 pt square of four tiles, `--o-bg` and `--o-accent` over
/// `--o-green` and `--o-red`.
pub(crate) fn launcher_swatch(p: &PaletteDef, t: &PocketTokens) -> El {
    let tile = |rgb: u32| el().grow(1.0).flex_basis(0.0).h_full().fill(color_u32(rgb));
    col()
        .size(28.0, 28.0)
        .radius((t.r_row - 1.0).max(0.0))
        .clip_rounded((t.r_row - 1.0).max(0.0))
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .child(tile(p.bg))
                .child(tile(p.accent)),
        )
        .child(
            row()
                .w_full()
                .grow(1.0)
                .child(tile(p.green))
                .child(tile(p.red)),
        )
}
