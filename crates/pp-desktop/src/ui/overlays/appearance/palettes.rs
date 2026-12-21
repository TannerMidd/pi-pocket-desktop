//! The Colors grid of Appearance, as the web `ThemeCard` (`web/sheets/appearance.js:46-90`) draws
//! it: each card is a tiny desktop in the palette's own colors (`style.css:18499-18636`).

use pp_state::{PALETTES, Palette, PaletteDef, palette_by_id, server_palette, server_palette_ids};
use rune::{Color, El, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::sheets_settings::widgets::sheet_toggle;
use crate::worker::BackendCommand;

const CARD_MIN_W: f32 = 152.0;

/// The palette tokens a card paints with (`themeVars`).
#[derive(Clone, Copy, Hash)]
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
fn mini_desk(c: CardColors, t: &PocketTokens) -> El {
    // One decorative drawing, not eleven layout nodes for every palette.
    rune::canvas_with(move |[w, h], _| {
        let mut desk = rune::Shape::new();
        let room = (w - 12.0).max(0.0);
        let left = room * 0.34;
        let height = h - 12.0;
        let accent = color_u32(c.accent);
        let line = over(c.bg, c.fg, 0.4);
        for (x, width, border) in [
            (6.0, left, over(c.bg, c.fg, 0.13)),
            (11.0 + left, room - left - 5.0, accent),
        ] {
            if width < 12.0 || height < 32.0 {
                continue;
            }
            let inner = width - 12.0;
            desk = desk
                .rounded_rect([x, 6.0, width, height], 5.0, border)
                .rounded_rect(
                    [x + 1.0, 7.0, width - 2.0, height - 2.0],
                    4.0,
                    color_u32(c.bg),
                )
                .rounded_rect([x + 6.0, 12.0, inner * 0.8, 4.0], 2.0, line)
                .rounded_rect([x + 6.0, 20.0, inner * 0.55, 4.0], 2.0, line)
                .rounded_rect(
                    [x + 6.0 + inner * 0.7, h - 20.0, inner * 0.3, 8.0],
                    3.0,
                    accent,
                );
        }
        desk
    })
    .w_full()
    .h(62.0)
    .radius(t.r_row)
    .fill(color_u32(c.bg_darker))
}

/// `.tc-dots`: 10 pt squares, 3 pt corners, 4 pt apart.
fn dot_row(dots: [u32; 6]) -> El {
    let mut strip = rune::Shape::with_capacity(dots.len());
    for (i, dot) in dots.into_iter().enumerate() {
        strip = strip.rounded_rect([14.0 * i as f32, 0.0, 10.0, 10.0], 3.0, color_u32(dot));
    }
    rune::canvas(strip).size(80.0, 10.0)
}

/// `.tc-name`, with `<small>light</small>` for a light palette. Wraps instead of truncating so
/// long titles like `Pocket neutral light` show in full next to or above the `light` badge
/// (X-276).
fn card_name(name: &str, light: bool, c: CardColors, k: &Kit) -> El {
    let title = text(name)
        .font(k.ty.ui_medium)
        .color(color_u32(c.fg_bright))
        .flow();
    if !light {
        return title.w_full();
    }
    row()
        .w_full()
        .min_w(0.0)
        .flex_wrap()
        .gap(4.0)
        .items_center()
        .child(title)
        .child(
            text("light")
                .font(k.ty.small)
                .color(over(c.bg, c.fg_bright, 0.6))
                .a11y_hidden(),
        )
}

/// Accessible name for a palette card: starts with the visible title and notes light palettes
/// without repeating "light" when the title already includes it (AY-13).
fn palette_card_label(name: &str, light: bool) -> String {
    if light && !name.to_ascii_lowercase().contains("light") {
        format!("{name}, light")
    } else {
        name.to_string()
    }
}

/// The frame of a card: `.theme-card` (the palette ground and text, a hairline of its own text
/// color, the accent on hover) and `.theme-card.on` (the accent border and a ring 2 pt out).
fn card_frame(key: String, on: bool, previewed: bool, c: CardColors, t: &PocketTokens) -> El {
    let accent = color_u32(c.accent);
    let frame = col()
        .key(key)
        .pt(12.0)
        .px(12.0)
        .pb(12.0)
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
        .hover_border(accent);
    if on { frame.outline(2.0, 2.0, accent) } else { frame }
}

pub(super) fn render_palette_grid(
    s: &DesktopState,
    is_desktop_theme: bool,
    chrome: u64,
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
    let desktop_previewed = s.app.preview_palette_id.as_deref() == Some("desktop");
    let desktop_title = format!("Desktop · {}", desktop_palette.name);
    let desktop_label = palette_card_label(&desktop_title, desktop_palette.is_light);
    let desktop_desc = "Follows your Omarchy theme.";
    let desktop_body = card_frame(
        "pal-card-desktop-omarchy".to_string(),
        is_desktop_theme,
        desktop_previewed,
        dc,
        t,
    )
    .w_full()
    .help("Follow your Omarchy desktop theme")
    .child(
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(
                el().w_frac(0.42)
                    .min_h(70.0)
                    .child(mini_desk(dc, t).h(70.0))
                    .a11y_hidden(),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(card_name(&desktop_title, desktop_palette.is_light, dc, k))
                    .child(
                        text(desktop_desc)
                            .font(k.ty.small)
                            .color(over(dc.bg, dc.fg, 0.75))
                            .a11y_hidden(),
                    )
                    .child(dot_row(dc.dots).a11y_hidden()),
            ),
    );
    let desktop_card = sheet_toggle(
        desktop_body,
        desktop_label,
        Some(desktop_desc),
        is_desktop_theme,
        k,
        |st: &mut DesktopState| {
            st.select_theme_id("desktop");
            st.save_prefs();
            st.send_command(BackendCommand::LoadDesktopTheme);
            st.send_command(BackendCommand::SetDesktopThemePolling { enabled: true });
        },
    )
    .on_hover_change(|st: &mut DesktopState, inside: bool, _tx: &mut Tx| {
        if inside {
            st.app.preview_palette_id = Some("desktop".to_string());
        } else if st.app.preview_palette_id.as_deref() == Some("desktop") {
            st.app.preview_palette_id = None;
        }
    })
    .on_focus_within_change(|st: &mut DesktopState, within: bool, _tx: &mut Tx| {
        if within {
            st.app.preview_palette_id = Some("desktop".to_string());
        } else if st.app.preview_palette_id.as_deref() == Some("desktop") {
            st.app.preview_palette_id = None;
        }
    });

    let is_server_theme = !is_desktop_theme
        && palette_by_id(&s.theme_id).is_none()
        && s.app
            .server_themes
            .as_deref()
            .and_then(|themes| {
                server_palette(themes, &s.theme_id, crate::theme_kit::system_light(s))
            })
            .is_some();
    // Include every displayed server color and title: a folder can change without a new id.
    let mut folders = Vec::new();
    if let Some(themes) = s.app.server_themes.as_deref() {
        for id in server_palette_ids(themes) {
            if palette_by_id(&id).is_none()
                && let Some(pal) = server_palette(themes, &id, crate::theme_kit::system_light(s))
            {
                folders.push((id, pal));
            }
        }
    }
    let folder_key: Vec<_> = folders
        .iter()
        .map(|(id, p)| (id, &p.name, p.is_light, CardColors::from(p)))
        .collect();
    let cards = rune::memo(
        "pal-grid",
        (
            chrome,
            is_desktop_theme,
            is_server_theme,
            &s.theme_id,
            s.app.palette_index,
            &s.app.preview_palette_id,
            folder_key,
        ),
        || {
            let mut cards = el()
                .key("pal-grid")
                .w_full()
                .auto_fill_columns(CARD_MIN_W)
                .gap(12.0);
            for (idx, pal) in PALETTES.iter().enumerate() {
                let selected = !is_desktop_theme && !is_server_theme && s.app.palette_index == idx;
                let previewed = s.app.preview_palette_id.as_deref() == Some(pal.id);
                cards = cards.child(rune::memo(
                    format!("pal-card-{}", pal.id),
                    (chrome, selected, previewed),
                    || render_palette_card(pal, selected, previewed, k, t),
                ));
            }
            for (id, pal) in &folders {
                let selected = &s.theme_id == id;
                let previewed = s.app.preview_palette_id.as_deref() == Some(id.as_str());
                cards = cards.child(render_server_palette_card(
                    id.clone(),
                    pal,
                    selected,
                    previewed,
                    k,
                    t,
                ));
            }
            cards
        },
    );

    col().w_full().gap(12.0).child(desktop_card).child(cards)
}

fn render_palette_card(
    pal: &PaletteDef,
    selected: bool,
    previewed: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let pal_id = pal.id;
    let c = CardColors::from(pal);
    let label = palette_card_label(pal.name, pal.is_light);
    let card = card_frame(format!("pal-card-{}", pal.id), selected, previewed, c, t)
        .min_w(0.0)
        .help(pal.name)
        .child(mini_desk(c, t).a11y_hidden())
        .child(card_name(pal.name, pal.is_light, c, k))
        .child(dot_row(c.dots).key(format!("pal-dots-{}", pal.id)).a11y_hidden());
    sheet_toggle(card, label, None, selected, k, move |st: &mut DesktopState| {
        st.select_theme_id(pal_id);
        st.save_prefs();
    })
    .min_w(0.0)
    .on_hover_change(move |st: &mut DesktopState, inside: bool, _tx: &mut Tx| {
        if inside {
            st.app.preview_palette_id = Some(pal_id.to_string());
        } else if st.app.preview_palette_id.as_deref() == Some(pal_id) {
            st.app.preview_palette_id = None;
        }
    })
    .on_focus_within_change(move |st: &mut DesktopState, within: bool, _tx: &mut Tx| {
        if within {
            st.app.preview_palette_id = Some(pal_id.to_string());
        } else if st.app.preview_palette_id.as_deref() == Some(pal_id) {
            st.app.preview_palette_id = None;
        }
    })
}

/// A card for a palette of a server theme folder (`<id>`, `<id>@dark`, or `<id>@light`).
fn render_server_palette_card(
    id: String,
    pal: &Palette,
    selected: bool,
    previewed: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let c = CardColors::from(pal);
    let key = format!("pal-card-{id}");
    let label = palette_card_label(&pal.name, pal.is_light);
    let hover_id = id.clone();
    let focus_id = id.clone();
    let card = card_frame(key, selected, previewed, c, t)
        .min_w(0.0)
        .help(pal.name.clone())
        .child(mini_desk(c, t).a11y_hidden())
        .child(card_name(&pal.name, pal.is_light, c, k))
        .child(dot_row(c.dots).a11y_hidden());
    sheet_toggle(card, label, None, selected, k, move |st: &mut DesktopState| {
        st.select_theme_id(id.clone());
    })
    .min_w(0.0)
    .on_hover_change(move |st: &mut DesktopState, inside: bool, _tx: &mut Tx| {
        if inside {
            st.app.preview_palette_id = Some(hover_id.clone());
        } else if st.app.preview_palette_id.as_deref() == Some(hover_id.as_str()) {
            st.app.preview_palette_id = None;
        }
    })
    .on_focus_within_change(move |st: &mut DesktopState, within: bool, _tx: &mut Tx| {
        if within {
            st.app.preview_palette_id = Some(focus_id.clone());
        } else if st.app.preview_palette_id.as_deref() == Some(focus_id.as_str()) {
            st.app.preview_palette_id = None;
        }
    })
}

/// The launcher's swatch of a palette (`.launcher-item .swatch`, `web/launcher.js:1368-1377`,
/// `style.css:18263-18272`): a 28 pt square of four tiles, `--o-bg` and `--o-accent` over
/// `--o-green` and `--o-red`.
pub(crate) fn launcher_swatch(p: &crate::theme_kit::PocketPaletteSpec, t: &PocketTokens) -> El {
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

#[cfg(test)]
mod t80_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use pp_protocol::types::{ServerEvent, ThemeInfo};
    use rune::{Env, Runtime};
    use tokio::sync::mpsc::unbounded_channel;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::rect_of;
    use crate::theme_kit::PocketTheme;
    use crate::worker::BackendEvent;

    const THEMES: &str = r##"[
      {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
       "fonts": [], "rev": "r1", "usable": true},
      {"id": "cat", "name": "Cat", "builtIn": false, "css": [],
       "colors": {"mode": "dark", "background": "#1e1e2e", "foreground": "#cdd6f4", "accent": "#89b4fa"},
       "colorsLight": {"mode": "light", "background": "#eff1f5", "foreground": "#4c4f69", "accent": "#1e66f5"},
       "fonts": [], "rev": "c1", "usable": true}
    ]"##;

    fn make_state() -> DesktopState {
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        let (tx, _rx) = unbounded_channel();
        st.cmd_tx = Some(tx);
        let list: Vec<ThemeInfo> = serde_json::from_str(THEMES).expect("theme list parses");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(list)));
        st.select_theme_id("gruvbox");
        st
    }

    fn scroll_into_view(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        for _ in 0..24 {
            let scroller = rect_of(rt, "settings-workspace-scroll");
            let target = rect_of(rt, key);
            if target[1] >= scroller[1] + 4.0
                && target[1] + target[3] <= scroller[1] + scroller[3] - 4.0
            {
                break;
            }
            let delta = if target[1] + target[3] > scroller[1] + scroller[3] - 4.0 {
                -((target[1] + target[3]) - (scroller[1] + scroller[3] - 48.0)).max(160.0)
            } else {
                ((scroller[1] + 48.0) - target[1]).max(160.0)
            };
            rt.wheel(
                scroller[0] + scroller[2] * 0.5,
                scroller[1] + scroller[3] * 0.5,
                delta,
            );
            for _ in 0..4 {
                *clock += 0.25;
                rt.frame(*clock);
            }
        }
    }

    #[test]
    fn palette_grid_reloads_server_colors_and_name_without_a_new_id() {
        let mut rt = Runtime::new(
            make_state(),
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.25);
        rt.update(|s, _| {
            let cat = &mut s.app.server_themes.as_mut().unwrap()[1];
            cat.colors
                .as_mut()
                .unwrap()
                .insert("background".into(), "#253049".into());
        });
        rt.frame(0.25);
        let cat = |e: &rune::ElementInfo| !e.exiting && e.key.as_deref() == Some("pal-card-cat");
        assert_eq!(
            rt.elements().into_iter().find(cat).unwrap().fill,
            super::color_u32(0x253049)
        );
        rt.update(|s, _| s.app.server_themes.as_mut().unwrap()[1].name = "Kitten".into());
        rt.frame(0.25);
        let card = rt.elements().into_iter().find(cat).unwrap();
        assert!(card.help.as_deref().unwrap().contains("Kitten"));
    }

    #[test]
    fn t80_x180_server_card_hover_previews() {
        let mut rt = Runtime::new(
            make_state(),
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.5;
            rt.frame(clock);
        }
        assert_eq!(PocketTheme::from_state(&rt.state).spec.bg, 0x282828, "starts on Gruvbox");

        // Hover server theme card `cat` -> live preview switches to Cat dark (#1e1e2e).
        scroll_into_view(&mut rt, "pal-card-cat", &mut clock);
        let cat_rect = rect_of(&rt, "pal-card-cat");
        rt.pointer_move(cat_rect[0] + cat_rect[2] * 0.5, cat_rect[1] + cat_rect[3] * 0.5);
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            PocketTheme::from_state(&rt.state).spec.bg,
            0x1e1e2e,
            "X-180: hovering server palette card `cat` must preview its dark colors"
        );
        assert_eq!(rt.state.theme_id, "gruvbox", "hover preview must not overwrite chosen theme_id");

        // Hover server light half card `cat@light` -> previews Cat light (#eff1f5).
        scroll_into_view(&mut rt, "pal-card-cat@light", &mut clock);
        let light_rect = rect_of(&rt, "pal-card-cat@light");
        rt.pointer_move(
            light_rect[0] + light_rect[2] * 0.5,
            light_rect[1] + light_rect[3] * 0.5,
        );
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            PocketTheme::from_state(&rt.state).spec.bg,
            0xeff1f5,
            "X-180: hovering server palette card `cat@light` must preview its light colors"
        );

        // Moving pointer off the card reverts to Gruvbox (#282828).
        rt.pointer_move(8.0, 8.0);
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            PocketTheme::from_state(&rt.state).spec.bg,
            0x282828,
            "X-180: leaving server palette card must revert to the active palette"
        );

        // Built-in palette hover preview still works (`nord` = #2e3440).
        scroll_into_view(&mut rt, "pal-card-nord", &mut clock);
        let nord_rect = rect_of(&rt, "pal-card-nord");
        rt.pointer_move(
            nord_rect[0] + nord_rect[2] * 0.5,
            nord_rect[1] + nord_rect[3] * 0.5,
        );
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(
            PocketTheme::from_state(&rt.state).spec.bg,
            0x2e3440,
            "X-180: built-in palette card hover preview must keep working"
        );
        rt.pointer_move(8.0, 8.0);
        clock += 0.25;
        rt.frame(clock);
        assert_eq!(PocketTheme::from_state(&rt.state).spec.bg, 0x282828);
    }

    #[test]
    fn t132_x276_palette_title_not_cut_at_1280() {
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        st.select_theme_id("pocket-light");

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }

        crate::text_flow::check::assert_no_horizontal_overflow(
            &rt,
            "pal-grid",
            "X-276: palette grid at 1280x800",
        );

        let all = rt.elements();
        let card_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("pal-card-pocket-light"))
            .expect("pal-card-pocket-light must exist");
        let is_descendant = |mut idx: usize, ancestor: usize| -> bool {
            while let Some(p) = all[idx].parent {
                if p == ancestor {
                    return true;
                }
                idx = p;
            }
            false
        };

        let title = all
            .iter()
            .enumerate()
            .find(|&(idx, e)| {
                !e.exiting
                    && e.text.as_deref() == Some("Pocket neutral light")
                    && is_descendant(idx, card_idx)
            })
            .map(|(_, e)| e)
            .expect("Pocket neutral light title must render inside pal-card-pocket-light");
        assert!(
            !title.text_cut,
            "X-276: `Pocket neutral light` must not be truncated at 1280x800 (rect={:?}, card={:?})",
            title.rect,
            all[card_idx].rect
        );
        assert!(
            title.rect[2] > 0.0 && title.rect[3] > 0.0,
            "title must have non-zero size: {:?}",
            title.rect
        );

        let badge = all
            .iter()
            .enumerate()
            .find(|&(idx, e)| {
                !e.exiting
                    && e.text.as_deref() == Some("light")
                    && is_descendant(idx, card_idx)
            })
            .map(|(_, e)| e)
            .expect("light badge must render inside pal-card-pocket-light");
        assert!(
            badge.rect[2] > 0.0 && badge.rect[3] > 0.0,
            "light badge must have non-zero size: {:?}",
            badge.rect
        );
        let card_rect = all[card_idx].rect;
        let overlaps = title.rect[0] < badge.rect[0] + badge.rect[2] - 0.5
            && badge.rect[0] < title.rect[0] + title.rect[2] - 0.5
            && title.rect[1] < badge.rect[1] + badge.rect[3] - 0.5
            && badge.rect[1] < title.rect[1] + title.rect[3] - 0.5;
        assert!(
            !overlaps,
            "X-276: title {:?} and light badge {:?} must not overlap inside card {:?}",
            title.rect, badge.rect, card_rect
        );
        assert!(
            title.rect[0] + title.rect[2] <= card_rect[0] + card_rect[2] + 0.5
                && badge.rect[0] + badge.rect[2] <= card_rect[0] + card_rect[2] + 0.5,
            "X-276: title {:?} and light badge {:?} must fit inside card {:?}",
            title.rect, badge.rect, card_rect
        );

        for pal in pp_state::PALETTES {
            let key = format!("pal-card-{}", pal.id);
            let c_idx = all
                .iter()
                .position(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
                .unwrap_or_else(|| panic!("palette card {key} must exist"));
            let name_el = all
                .iter()
                .enumerate()
                .find(|&(idx, e)| {
                    !e.exiting
                        && e.text.as_deref() == Some(pal.name)
                        && is_descendant(idx, c_idx)
                })
                .map(|(_, e)| e)
                .unwrap_or_else(|| panic!("title `{}` must exist in {key}", pal.name));
            assert!(
                !name_el.text_cut,
                "X-276: palette card title `{}` must not be truncated at 1280x800 (rect={:?}, card={:?})",
                pal.name,
                name_el.rect,
                all[c_idx].rect
            );
        }
    }
}

#[cfg(test)]
mod a11y13_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use pp_protocol::types::{ServerEvent, ThemeInfo};
    use pp_state::{ActiveModal, ConnectionStatus, PALETTES, ThemeLook};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc::unbounded_channel;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};
    use crate::worker::BackendEvent;

    const A11Y13_SERVER_THEMES: &str = r##"[
      {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
       "fonts": [], "rev": "r1", "usable": true},
      {"id": "lantern", "name": "Lantern", "builtIn": true, "css": ["/themes/lantern/r1/theme.css"],
       "colors": {"mode": "dark", "background": "#211e1b", "foreground": "#ddd3c4", "accent": "#d0a463"},
       "fonts": [], "rev": "r1", "usable": true},
      {"id": "gallery-look", "name": "Gallery Look",
       "description": "A stylesheet-only look from the gallery",
       "builtIn": false, "css": ["/themes/gallery-look/g1/theme.css"],
       "fonts": [], "rev": "g1", "usable": true},
      {"id": "cat", "name": "Cat", "builtIn": false, "css": [],
       "colors": {"mode": "dark", "background": "#1e1e2e", "foreground": "#cdd6f4", "accent": "#89b4fa"},
       "colorsLight": {"mode": "light", "background": "#eff1f5", "foreground": "#4c4f69", "accent": "#1e66f5"},
       "fonts": [], "rev": "c1", "usable": true}
    ]"##;

    fn make_appearance_state(with_server_themes: bool) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.app.look = ThemeLook::Pocket;
        st.select_theme_id("gruvbox");
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        let (tx, _rx) = unbounded_channel();
        st.cmd_tx = Some(tx);
        if with_server_themes {
            let list: Vec<ThemeInfo> =
                serde_json::from_str(A11Y13_SERVER_THEMES).expect("theme list parses");
            st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(list)));
        }
        st.app.active_modal = Some(ActiveModal::Appearance);
        st
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    #[inline(never)]
    fn scenario_appearance_cards_audit_and_names() {
        let st = make_appearance_state(true);
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 1..=6 {
            rt.frame(f64::from(step) * 0.25);
        }

        assert_no_horizontal_overflow(&rt, "settings-workspace-scroll", "A11Y-13 appearance scroll");

        let els = rt.elements();
        let audit = rt.a11y_audit();
        let mut expected_cards: Vec<(String, String)> = vec![
            ("look-card-pocket".into(), "Pocket".into()),
            ("look-card-lantern".into(), "Lantern".into()),
            ("look-card-gallery-look".into(), "Gallery Look".into()),
            ("pal-card-desktop-omarchy".into(), "Desktop · ".into()),
            ("pal-card-cat".into(), "Cat".into()),
            ("pal-card-cat@light".into(), "Cat".into()),
        ];
        for pal in PALETTES {
            expected_cards.push((format!("pal-card-{}", pal.id), pal.name.to_string()));
        }

        let mut failures: Vec<String> = Vec::new();
        for (key, visible_prefix) in &expected_cards {
            let Some(el) = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
            else {
                failures.push(format!("missing `{key}`"));
                continue;
            };
            if el.role != "button" {
                failures.push(format!("`{key}` role={:?}, expected \"button\"", el.role));
            }
            if !el.focusable {
                failures.push(format!("`{key}` is not Tab-focusable"));
            }
            if el.target[2] < 24.0 || el.target[3] < 24.0 {
                failures.push(format!(
                    "`{key}` hit target {}x{} < 24x24",
                    el.target[2], el.target[3]
                ));
            }
            let name = el
                .accessible_name
                .as_deref()
                .or(el.label.as_deref())
                .unwrap_or_default();
            if !name.starts_with(visible_prefix.as_str()) {
                failures.push(format!(
                    "`{key}` name {name:?} does not start with {visible_prefix:?}"
                ));
            }
            for issue in &audit {
                if issue.key.as_deref() == Some(key.as_str())
                    && matches!(
                        issue.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                    )
                {
                    failures.push(format!("`{key}` audit {issue:?}"));
                }
            }
        }

        let budget_counts = measure_prefixes(
            View::Appearance,
            (1280.0, 800.0),
            &["look-card-", "pal-card-", "appearance-"],
        );
        if budget_counts != Counts::default() {
            let all_audit: Vec<String> = audit.iter().map(|i| format!("{i:?}")).collect();
            failures.push(format!(
                "View::Appearance budget counts = {budget_counts:?} (expected all 0); audit = {all_audit:?}"
            ));
        }

        assert!(
            failures.is_empty(),
            "AY-13 appearance card a11y failures ({}):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    #[inline(never)]
    fn scenario_appearance_tab_stops_and_activation() {
        let st = make_appearance_state(false);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }

        let targets = [
            "look-card-pocket",
            "look-card-lantern",
            "pal-card-desktop-omarchy",
            "pal-card-nord",
            "pal-card-catppuccin-latte",
        ];
        let mut seen = std::collections::HashSet::new();
        let mut steps = 0usize;
        for step in 1..=400 {
            steps = step;
            press_key(&mut rt, Key::Tab, &mut clock);
            if let Some(focused) = rt.presented_focus_key().map(str::to_string) {
                if targets.contains(&focused.as_str()) && seen.insert(focused.clone()) {
                    for _ in 0..8 {
                        clock += 0.25;
                        rt.frame(clock);
                    }
                    let current_ring =
                        build_kit_cached_for_state(&rt.state).c.border_focus;
                    assert!(
                        has_kit_focus_ring(&mut rt, clock, current_ring)
                            || has_kit_focus_ring(&mut rt, clock, ring_color),
                        "AY-13: focused `{focused}` must paint the kit focus ring"
                    );
                }
                if seen.len() == targets.len() {
                    break;
                }
            }
        }
        eprintln!(
            "a11y13 appearance tab count: {steps} steps (reached {}/{} targets: {:?})",
            seen.len(),
            targets.len(),
            seen
        );
        for target in targets {
            assert!(
                seen.contains(target),
                "AY-13: Tab loop (bound 400, ran {steps}) did not reach `{target}`; reached={seen:?}"
            );
        }

        // Keyboard activation: Space on look-card-lantern selects Lantern; Return on pal-card-nord selects nord.
        let mut reached_lantern = false;
        let mut lantern_steps = 0usize;
        for step in 1..=400 {
            lantern_steps = step;
            if rt.presented_focus_key() == Some("look-card-lantern") {
                reached_lantern = true;
                break;
            }
            press_key(&mut rt, Key::Tab, &mut clock);
        }
        eprintln!("a11y13 tab to look-card-lantern: {lantern_steps} steps");
        assert!(reached_lantern, "AY-13: Tab must reach look-card-lantern");
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.look,
            ThemeLook::Lantern,
            "AY-13: Space on look-card-lantern must choose Lantern look"
        );

        let mut reached_nord = false;
        let mut nord_steps = 0usize;
        for step in 1..=400 {
            nord_steps = step;
            if rt.presented_focus_key() == Some("pal-card-nord") {
                reached_nord = true;
                break;
            }
            press_key(&mut rt, Key::Tab, &mut clock);
        }
        eprintln!("a11y13 tab to pal-card-nord: {nord_steps} steps");
        assert!(reached_nord, "AY-13: Tab must reach pal-card-nord");
        press_key(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.theme_id, "nord",
            "AY-13: Return on pal-card-nord must choose nord palette"
        );
    }

    #[test]
    fn a11y13_appearance_cards_names_and_tab_stops() {
        scenario_appearance_cards_audit_and_names();
        scenario_appearance_tab_stops_and_activation();
    }
}
