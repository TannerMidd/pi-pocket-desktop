use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Visual layout/chrome look for Pi Pocket Desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeLook {
    /// Graphite planes, right-aligned user bubbles, 12-16px radii, warm coral CTA.
    #[default]
    Pocket,
    /// Warm brown-grey editorial reading look, left amber bar on prompts, quiet tools.
    Lantern,
}

impl ThemeLook {
    pub const ALL: &'static [ThemeLook] = &[ThemeLook::Pocket, ThemeLook::Lantern];

    pub fn id(self) -> &'static str {
        match self {
            Self::Pocket => "pocket",
            Self::Lantern => "lantern",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pocket => "Pocket",
            Self::Lantern => "Lantern",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Pocket => "Graphite planes, floating bubbles, warm coral actions",
            Self::Lantern => "Warm editorial reading surface, amber bars, quiet tools",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "pocket" => Some(Self::Pocket),
            "lantern" => Some(Self::Lantern),
            _ => None,
        }
    }
}

/// The hue of the theme accent (`--hue`) in the web app's Pocket look (`web/themes/pocket/theme.css`).
/// The π tile, `+ New`, the active rail mark, and the assistant π take their color from it (SA-02).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AccentHue {
    /// Every palette except Pocket neutral: the palette's own accent (`--hue: var(--o-accent)`).
    #[default]
    Palette,
    /// Pocket neutral: luminous warm coral (`--hue: #ff7a5c`).
    PocketNeutral,
    /// Pocket neutral light: a deeper coral (`--hue: #e05638`).
    PocketNeutralLight,
}

impl AccentHue {
    /// Pocket neutral's coral (`:root[data-colors^="pocket-neutral"]`).
    pub const POCKET_NEUTRAL: u32 = 0xff7a5c;
    /// Pocket neutral light's coral (`:root[data-mode="light"][data-colors="pocket-neutral-light"]`).
    pub const POCKET_NEUTRAL_LIGHT: u32 = 0xe05638;

    /// Maps a palette id (desktop `pocket-dark` and `pocket-light`, or a web id) to its hue. As the
    /// web selectors do, every id that starts with `pocket-neutral` takes the coral.
    pub fn of_palette(id: &str, is_light: bool) -> Self {
        if is_light && matches!(id, "pocket-light" | "pocket-neutral-light") {
            Self::PocketNeutralLight
        } else if matches!(id, "pocket-dark" | "pocket-light") || id.starts_with("pocket-neutral") {
            Self::PocketNeutral
        } else {
            Self::Palette
        }
    }

    /// The packed `0xRRGGBB` hue for a palette whose own accent is `accent`.
    pub fn rgb(self, accent: u32) -> u32 {
        match self {
            Self::Palette => accent,
            Self::PocketNeutral => Self::POCKET_NEUTRAL,
            Self::PocketNeutralLight => Self::POCKET_NEUTRAL_LIGHT,
        }
    }
}

/// Color palette definition using packed 0xRRGGBB sRGB values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteDef {
    pub id: &'static str,
    pub name: &'static str,
    pub is_light: bool,
    pub look_hint: ThemeLook,
    pub bg: u32,
    pub bg_dark: u32,
    pub bg_darker: u32,
    pub bg_light: u32,
    pub fg: u32,
    pub fg_dim: u32,
    pub fg_bright: u32,
    pub accent: u32,
    pub brand: u32,
    pub selection: u32,
    pub red: u32,
    pub yellow: u32,
    pub green: u32,
    pub cyan: u32,
    pub blue: u32,
    pub magenta: u32,
}

/// Owned runtime color palette (supports both built-in static palettes and dynamic desktop themes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    pub id: String,
    pub name: String,
    pub is_light: bool,
    pub look_hint: ThemeLook,
    pub bg: u32,
    pub bg_dark: u32,
    pub bg_darker: u32,
    pub bg_light: u32,
    pub fg: u32,
    pub fg_dim: u32,
    pub fg_bright: u32,
    pub accent: u32,
    pub brand: u32,
    pub selection: u32,
    pub red: u32,
    pub yellow: u32,
    pub green: u32,
    pub cyan: u32,
    pub blue: u32,
    pub magenta: u32,
}

impl From<&PaletteDef> for Palette {
    fn from(p: &PaletteDef) -> Self {
        Self {
            id: p.id.to_string(),
            name: p.name.to_string(),
            is_light: p.is_light,
            look_hint: p.look_hint,
            bg: p.bg,
            bg_dark: p.bg_dark,
            bg_darker: p.bg_darker,
            bg_light: p.bg_light,
            fg: p.fg,
            fg_dim: p.fg_dim,
            fg_bright: p.fg_bright,
            accent: p.accent,
            brand: p.brand,
            selection: p.selection,
            red: p.red,
            yellow: p.yellow,
            green: p.green,
            cyan: p.cyan,
            blue: p.blue,
            magenta: p.magenta,
        }
    }
}

impl PaletteDef {
    /// The hue of the theme accent, as the web Pocket look picks it ([`AccentHue`]).
    pub fn accent_hue(&self) -> AccentHue {
        AccentHue::of_palette(self.id, self.is_light)
    }
}

/// Parses `#rgb`, `#rrggbb`, `#rrggbbaa`, or `rgb(r, g, b)` into a packed `0xRRGGBB` value.
pub fn parse_css_hex_color(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if !s.is_ascii() {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        match hex.len() {
            3 | 4 => {
                let r = u32::from_str_radix(&hex[0..1], 16).ok()?;
                let g = u32::from_str_radix(&hex[1..2], 16).ok()?;
                let b = u32::from_str_radix(&hex[2..3], 16).ok()?;
                Some(((r * 17) << 16) | ((g * 17) << 8) | (b * 17))
            }
            6 | 8 => u32::from_str_radix(&hex[..6], 16).ok(),
            _ => None,
        }
    } else if let Some(inner) = s
        .strip_prefix("rgb(")
        .or_else(|| s.strip_prefix("rgba("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let mut parts = inner.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|p| !p.is_empty());
        let r = parts.next()?.parse::<u8>().ok()? as u32;
        let g = parts.next()?.parse::<u8>().ok()? as u32;
        let b = parts.next()?.parse::<u8>().ok()? as u32;
        Some((r << 16) | (g << 8) | b)
    } else {
        None
    }
}

impl Palette {
    /// The hue of the theme accent, as the web Pocket look picks it ([`AccentHue`]).
    pub fn accent_hue(&self) -> AccentHue {
        AccentHue::of_palette(&self.id, self.is_light)
    }

    /// Builds a [`Palette`] from an Omarchy `colors.toml` color map returned by `GET /api/theme`.
    ///
    /// The mapping is the web app's (`paletteOf("desktop")` and `themeVars` in `web/theme.js`): the
    /// tokens of [`ThemeVars::from_colors`], and light only when `mode = "light"` (X-34). So one
    /// Omarchy theme has the same colors on the desktop and on the web.
    pub fn from_desktop_theme(name: &str, colors: &HashMap<String, String>) -> Palette {
        // The web names a desktop theme that is one of its palettes by that palette's name.
        let display_name = if name.trim().is_empty() {
            "Desktop".to_string()
        } else if let Some((_, known)) = palette_by_id(name.trim()) {
            known.name.to_string()
        } else {
            name.trim().to_string()
        };
        Palette::from_theme_vars(
            "desktop",
            display_name,
            &ThemeVars::from_colors(colors),
            colors_mode_is_light(colors),
            ThemeLook::Pocket,
        )
    }
}

/// The built-in palettes: the web app's palettes (`web/themes.js` in pi-pocket, in the order of its
/// `themeIds`: dark, then light), then Lantern (the colors of the built-in `web/themes/lantern` folder).
/// Each slot holds the CSS token that `themeVars` (`web/theme.js`) makes from the palette (see the table on
/// [`ThemeVars`]); `brand` is `--o-orange`. Four ids are the desktop's own and stay for saved preferences:
/// `pocket-dark` (web `pocket-neutral`), `pocket-light` (`pocket-neutral-light`), `catppuccin-mocha`
/// (`catppuccin`), and `rose-pine-light` (`rose-pine`); [`palette_by_id`] also takes the web ids.
pub const PALETTES: &[PaletteDef] = &[
    // `pocket-neutral`: web/themes.js:9-26
    PaletteDef {
        id: "pocket-dark",
        name: "Pocket neutral",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x14161b,
        bg_dark: 0x0f1116,
        bg_darker: 0x0a0b0f,
        bg_light: 0x1e222a,
        fg: 0xdce1ea,
        fg_dim: 0x8991a1,
        fg_bright: 0xf6f8fc,
        accent: 0x7aa6e0,
        brand: 0xff7a5c,
        selection: 0x262d3a,
        red: 0xed7282,
        yellow: 0xe5b869,
        green: 0x78c896,
        cyan: 0x6dc4c0,
        blue: 0x7aa6e0,
        magenta: 0xb896e8,
    },
    // `catppuccin`: web/themes.js:59-76
    PaletteDef {
        id: "catppuccin-mocha",
        name: "Catppuccin",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x1e1e2e,
        bg_dark: 0x161622,
        bg_darker: 0x101019,
        bg_light: 0x313244,
        fg: 0xcdd6f4,
        fg_dim: 0x6c7086,
        fg_bright: 0xcdd6f4,
        accent: 0x89b4fa,
        brand: 0xf6b6ab,
        selection: 0x45475a,
        red: 0xf38ba8,
        yellow: 0xf9e2af,
        green: 0xa6e3a1,
        cyan: 0x94e2d5,
        blue: 0x89b4fa,
        magenta: 0xf5c2e7,
    },
    // `ethereal`: web/themes.js:109-126
    PaletteDef {
        id: "ethereal",
        name: "Ethereal",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x060b1e,
        bg_dark: 0x040816,
        bg_darker: 0x030610,
        bg_light: 0x131a3a,
        fg: 0xffcead,
        fg_dim: 0x6d7db6,
        fg_bright: 0xffcead,
        accent: 0x7d82d9,
        brand: 0xeb8b54,
        selection: 0x252e56,
        red: 0xed5b5a,
        yellow: 0xe9bb4f,
        green: 0x92a593,
        cyan: 0xa3bfd1,
        blue: 0x7d82d9,
        magenta: 0xc89dc1,
    },
    // `everforest`: web/themes.js:134-151
    PaletteDef {
        id: "everforest",
        name: "Everforest",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x2d353b,
        bg_dark: 0x21272c,
        bg_darker: 0x181d20,
        bg_light: 0x343f44,
        fg: 0xd3c6aa,
        fg_dim: 0x4f585e,
        fg_bright: 0xd3c6aa,
        accent: 0x7fbbb3,
        brand: 0xe09d7f,
        selection: 0x3d484d,
        red: 0xe67e80,
        yellow: 0xdbbc7f,
        green: 0xa7c080,
        cyan: 0x83c092,
        blue: 0x7fbbb3,
        magenta: 0xd699b6,
    },
    // `gruvbox`: web/themes.js:184-201
    PaletteDef {
        id: "gruvbox",
        name: "Gruvbox",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x282828,
        bg_dark: 0x1e1e1e,
        bg_darker: 0x161616,
        bg_light: 0x3c3836,
        fg: 0xd4be98,
        fg_dim: 0x7c6f64,
        fg_bright: 0xd4be98,
        accent: 0x7daea3,
        brand: 0xe1875c,
        selection: 0x504945,
        red: 0xea6962,
        yellow: 0xd8a657,
        green: 0xa9b665,
        cyan: 0x89b482,
        blue: 0x7daea3,
        magenta: 0xd3869b,
    },
    // `hackerman`: web/themes.js:209-226
    PaletteDef {
        id: "hackerman",
        name: "Hackerman",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x0b0c16,
        bg_dark: 0x080910,
        bg_darker: 0x06060c,
        bg_light: 0x151828,
        fg: 0xddf7ff,
        fg_dim: 0x6a6e95,
        fg_bright: 0xddf7ff,
        accent: 0x82fb9c,
        brand: 0x50f7a3,
        selection: 0x1f253a,
        red: 0x50f872,
        yellow: 0x50f7d4,
        green: 0x4fe88f,
        cyan: 0x7cf8f7,
        blue: 0x829dd4,
        magenta: 0x86a7df,
    },
    // `kanagawa`: web/themes.js:235-252
    PaletteDef {
        id: "kanagawa",
        name: "Kanagawa",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x1f1f28,
        bg_dark: 0x17171e,
        bg_darker: 0x111116,
        bg_light: 0x223249,
        fg: 0xdcd7ba,
        fg_dim: 0x727169,
        fg_bright: 0xdcd7ba,
        accent: 0xdcd7ba,
        brand: 0xc17158,
        selection: 0x363646,
        red: 0xc34043,
        yellow: 0xc0a36e,
        green: 0x76946a,
        cyan: 0x6a9589,
        blue: 0x7e9cd8,
        magenta: 0x957fb8,
    },
    // `last-horizon`: web/themes.js:260-277
    PaletteDef {
        id: "last-horizon",
        name: "Last Horizon",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x0c0b0c,
        bg_dark: 0x090809,
        bg_darker: 0x060606,
        bg_light: 0x0c0b0c,
        fg: 0xfafcfb,
        fg_dim: 0x584e51,
        fg_bright: 0xe2dddc,
        accent: 0xb59790,
        brand: 0x6b5e73,
        selection: 0x584e51,
        red: 0xc38b7b,
        yellow: 0x6b5e73,
        green: 0x87a9b0,
        cyan: 0xa5a0b6,
        blue: 0xb59790,
        magenta: 0xc4d8e2,
    },
    // `lumon`: web/themes.js:286-303
    PaletteDef {
        id: "lumon",
        name: "Lumon",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x16242d,
        bg_dark: 0x101b21,
        bg_darker: 0x0b1216,
        bg_light: 0x1b2d40,
        fg: 0xd6e2ee,
        fg_dim: 0x4d86b0,
        fg_bright: 0xf2fcff,
        accent: 0x8bc9eb,
        brand: 0x8bc9eb,
        selection: 0x243d56,
        red: 0x4d86b0,
        yellow: 0x6fa4c9,
        green: 0x5e95bc,
        cyan: 0xb4e4f6,
        blue: 0x6fb8e3,
        magenta: 0x8bc9eb,
    },
    // `matte-black`: web/themes.js:336-353
    PaletteDef {
        id: "matte-black",
        name: "Matte Black",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x121212,
        bg_dark: 0x0d0d0d,
        bg_darker: 0x090909,
        bg_light: 0x1e1e1e,
        fg: 0xbebebe,
        fg_dim: 0x555555,
        fg_bright: 0xbebebe,
        accent: 0xe68e0d,
        brand: 0xc63d3d,
        selection: 0x2a2a2a,
        red: 0xd35f5f,
        yellow: 0xb91c1c,
        green: 0xffc107,
        cyan: 0xbebebe,
        blue: 0xe68e0d,
        magenta: 0xd35f5f,
    },
    // `miasma`: web/themes.js:361-378
    PaletteDef {
        id: "miasma",
        name: "Miasma",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x222222,
        bg_dark: 0x191919,
        bg_darker: 0x121212,
        bg_light: 0x2c2c2c,
        fg: 0xc2c2b0,
        fg_dim: 0x555555,
        fg_bright: 0xc2c2b0,
        accent: 0x78824b,
        brand: 0x8d6242,
        selection: 0x383838,
        red: 0x685742,
        yellow: 0xb36d43,
        green: 0x5f875f,
        cyan: 0xc9a554,
        blue: 0x78824b,
        magenta: 0xbb7744,
    },
    // `nord`: web/themes.js:386-403
    PaletteDef {
        id: "nord",
        name: "Nord",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x2e3440,
        bg_dark: 0x222730,
        bg_darker: 0x191c23,
        bg_light: 0x3b4252,
        fg: 0xd8dee9,
        fg_dim: 0x667080,
        fg_bright: 0xd8dee9,
        accent: 0x81a1c1,
        brand: 0xd5967a,
        selection: 0x434c5e,
        red: 0xbf616a,
        yellow: 0xebcb8b,
        green: 0xa3be8c,
        cyan: 0x88c0d0,
        blue: 0x81a1c1,
        magenta: 0xb48ead,
    },
    // `osaka-jade`: web/themes.js:411-428
    PaletteDef {
        id: "osaka-jade",
        name: "Osaka Jade",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x111c18,
        bg_dark: 0x0c1512,
        bg_darker: 0x090f0d,
        bg_light: 0x23372b,
        fg: 0xc1c497,
        fg_dim: 0x81b8a8,
        fg_bright: 0xf7e8b2,
        accent: 0x509475,
        brand: 0xa2734b,
        selection: 0x32473b,
        red: 0xff5345,
        yellow: 0x459451,
        green: 0x549e6a,
        cyan: 0x2dd5b7,
        blue: 0x509475,
        magenta: 0xd2689c,
    },
    // `retro-82`: web/themes.js:436-453
    PaletteDef {
        id: "retro-82",
        name: "Retro 82",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x05182e,
        bg_dark: 0x031222,
        bg_darker: 0x020c17,
        bg_light: 0x0a2540,
        fg: 0xf6dcac,
        fg_dim: 0x3f8f8a,
        fg_bright: 0xf6dcac,
        accent: 0xfaa968,
        brand: 0xfaa968,
        selection: 0x134e5a,
        red: 0xf85525,
        yellow: 0xe97b3c,
        green: 0x028391,
        cyan: 0x8cbfb8,
        blue: 0x3f8f8a,
        magenta: 0x3f8f8a,
    },
    // `ristretto`: web/themes.js:461-478
    PaletteDef {
        id: "ristretto",
        name: "Ristretto",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x2c2525,
        bg_dark: 0x211b1b,
        bg_darker: 0x181414,
        bg_light: 0x3d2f2a,
        fg: 0xe6d9db,
        fg_dim: 0x72696a,
        fg_bright: 0xe6d9db,
        accent: 0xf38d70,
        brand: 0xfb9a77,
        selection: 0x403e41,
        red: 0xfd6883,
        yellow: 0xf9cc6c,
        green: 0xadda78,
        cyan: 0x85dacc,
        blue: 0xf38d70,
        magenta: 0xa8a9eb,
    },
    // `solitude`: web/themes.js:511-528
    PaletteDef {
        id: "solitude",
        name: "Solitude",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x101315,
        bg_dark: 0x0c0e10,
        bg_darker: 0x080a0b,
        bg_light: 0x101315,
        fg: 0xcacccc,
        fg_dim: 0x4b4e55,
        fg_bright: 0xa5aeb4,
        accent: 0x798186,
        brand: 0xc9c2b4,
        selection: 0x343d41,
        red: 0x565d60,
        yellow: 0xd9dbdc,
        green: 0x9fa5a9,
        cyan: 0x707070,
        blue: 0x798186,
        magenta: 0xaeaeae,
    },
    // `tokyo-night`: web/themes.js:537-554
    PaletteDef {
        id: "tokyo-night",
        name: "Tokyo Night",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x1a1b26,
        bg_dark: 0x13141c,
        bg_darker: 0x0e0e14,
        bg_light: 0x24283b,
        fg: 0xa9b1d6,
        fg_dim: 0x565f89,
        fg_bright: 0xc0caf5,
        accent: 0x7aa2f7,
        brand: 0xeb927b,
        selection: 0x292e42,
        red: 0xf7768e,
        yellow: 0xe0af68,
        green: 0x9ece6a,
        cyan: 0x449dab,
        blue: 0x7aa2f7,
        magenta: 0xad8ee6,
    },
    // `vantablack`: web/themes.js:562-579
    PaletteDef {
        id: "vantablack",
        name: "Vantablack",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x000000,
        bg_dark: 0x090909,
        bg_darker: 0x070707,
        bg_light: 0x1a1a1a,
        fg: 0xffffff,
        fg_dim: 0x505050,
        fg_bright: 0xffffff,
        accent: 0x8d8d8d,
        brand: 0xb9b9b9,
        selection: 0x1a1a1a,
        red: 0xa4a4a4,
        yellow: 0xcecece,
        green: 0xb6b6b6,
        cyan: 0xb0b0b0,
        blue: 0x8d8d8d,
        magenta: 0x9b9b9b,
    },
    // `pocket-neutral-light`: web/themes.js:34-51
    PaletteDef {
        id: "pocket-light",
        name: "Pocket neutral light",
        is_light: true,
        look_hint: ThemeLook::Pocket,
        bg: 0xf5f7fa,
        bg_dark: 0xeceff4,
        bg_darker: 0xe4e8ef,
        bg_light: 0xffffff,
        fg: 0x1b2029,
        fg_dim: 0x5b6373,
        fg_bright: 0x10141c,
        accent: 0x386ab0,
        brand: 0xcc5036,
        selection: 0xdce4f2,
        red: 0xc84656,
        yellow: 0x9b6b18,
        green: 0x357c51,
        cyan: 0x2b787a,
        blue: 0x386ab0,
        magenta: 0x7b54a8,
    },
    // `catppuccin-latte`: web/themes.js:84-101
    PaletteDef {
        id: "catppuccin-latte",
        name: "Catppuccin Latte",
        is_light: true,
        look_hint: ThemeLook::Pocket,
        bg: 0xeff1f5,
        bg_dark: 0xe3e4e8,
        bg_darker: 0xd7d8dc,
        bg_light: 0xdce0e8,
        fg: 0x4c4f69,
        fg_dim: 0x9ca0b0,
        fg_bright: 0x4c4f69,
        accent: 0x1e66f5,
        brand: 0xd84e2b,
        selection: 0xccd0da,
        red: 0xd20f39,
        yellow: 0xdf8e1d,
        green: 0x40a02b,
        cyan: 0x179299,
        blue: 0x1e66f5,
        magenta: 0xea76cb,
    },
    // `flexoki-light`: web/themes.js:159-176
    PaletteDef {
        id: "flexoki-light",
        name: "Flexoki Light",
        is_light: true,
        look_hint: ThemeLook::Pocket,
        bg: 0xfffcf0,
        bg_dark: 0xf2efe4,
        bg_darker: 0xe5e2d8,
        bg_light: 0xe6e4d9,
        fg: 0x100f0f,
        fg_dim: 0x878580,
        fg_bright: 0x100f0f,
        accent: 0x205ea6,
        brand: 0xd0772b,
        selection: 0xcecdc3,
        red: 0xd14d41,
        yellow: 0xd0a215,
        green: 0x879a39,
        cyan: 0x3aa99f,
        blue: 0x205ea6,
        magenta: 0xce5d97,
    },
    // `lupine`: web/themes.js:311-328
    PaletteDef {
        id: "lupine",
        name: "Lupine",
        is_light: true,
        look_hint: ThemeLook::Pocket,
        bg: 0xfafafa,
        bg_dark: 0xececec,
        bg_darker: 0xdedede,
        bg_light: 0xf5f5f5,
        fg: 0x212121,
        fg_dim: 0x757575,
        fg_bright: 0x000000,
        accent: 0x3264eb,
        brand: 0x026fde,
        selection: 0xd0d0d0,
        red: 0xc900c4,
        yellow: 0x026fde,
        green: 0x4a2fd0,
        cyan: 0x0c67de,
        blue: 0x3264eb,
        magenta: 0x8a4ad7,
    },
    // `rose-pine`: web/themes.js:486-503
    PaletteDef {
        id: "rose-pine-light",
        name: "Rosé Pine",
        is_light: true,
        look_hint: ThemeLook::Pocket,
        bg: 0xfaf4ed,
        bg_dark: 0xede7e1,
        bg_darker: 0xe1dbd5,
        bg_light: 0xf2e9e1,
        fg: 0x575279,
        fg_dim: 0x9893a5,
        fg_bright: 0x575279,
        accent: 0x56949f,
        brand: 0xcf8057,
        selection: 0xdfdad9,
        red: 0xb4637a,
        yellow: 0xea9d34,
        green: 0x286983,
        cyan: 0xd7827e,
        blue: 0x56949f,
        magenta: 0x907aa9,
    },
    // `white`: web/themes.js:587-604
    PaletteDef {
        id: "white",
        name: "White",
        is_light: true,
        look_hint: ThemeLook::Pocket,
        bg: 0xffffff,
        bg_dark: 0xf5f5f5,
        bg_darker: 0xe8e8e8,
        bg_light: 0xc0c0c0,
        fg: 0x000000,
        fg_dim: 0xc0c0c0,
        fg_bright: 0x000000,
        accent: 0x6e6e6e,
        brand: 0x4a4a4a,
        selection: 0xc0c0c0,
        red: 0x2a2a2a,
        yellow: 0x4a4a4a,
        green: 0x3a3a3a,
        cyan: 0x3e3e3e,
        blue: 0x1a1a1a,
        magenta: 0x2e2e2e,
    },
    // `lantern`: web/themes/lantern/colors.toml:6-25
    PaletteDef {
        id: "lantern",
        name: "Lantern",
        is_light: false,
        look_hint: ThemeLook::Lantern,
        bg: 0x211e1b,
        bg_dark: 0x1b1816,
        bg_darker: 0x171412,
        bg_light: 0x2a2622,
        fg: 0xddd3c4,
        fg_dim: 0x8a8073,
        fg_bright: 0xebe3d6,
        accent: 0xd0a463,
        brand: 0xd69a6a,
        selection: 0x3a3125,
        red: 0xd98a7c,
        yellow: 0xd8b46a,
        green: 0xa3b58c,
        cyan: 0x8fb5ad,
        blue: 0x8fa8c8,
        magenta: 0xc49ab5,
    },
];

const FOLDER_DOT_PALETTE: [u32; 8] = [
    0x7aa6e0, // slate blue
    0xff7a5c, // warm coral
    0x78c896, // sage green
    0xe5b869, // amber gold
    0xb896e8, // soft violet
    0x6dc4c0, // teal cyan
    0xed7282, // rose pink
    0xd0a463, // warm ochre
];

/// Returns the palette at `index`, falling back to `PALETTES[0]` if out of bounds.
pub fn palette_at(index: usize) -> &'static PaletteDef {
    PALETTES.get(index).unwrap_or(&PALETTES[0])
}

/// The web ids of the palettes whose desktop id is its own (`web/themes.js` key, desktop id).
pub const WEB_PALETTE_IDS: [(&str, &str); 4] = [
    ("pocket-neutral", "pocket-dark"),
    ("pocket-neutral-light", "pocket-light"),
    ("catppuccin", "catppuccin-mocha"),
    ("rose-pine", "rose-pine-light"),
];

/// Finds a palette index and definition by its stable string identifier, or by its web id.
pub fn palette_by_id(id: &str) -> Option<(usize, &'static PaletteDef)> {
    let trimmed = id.trim();
    let needle = WEB_PALETTE_IDS
        .iter()
        .find(|(web, _)| web.eq_ignore_ascii_case(trimmed))
        .map_or(trimmed, |(_, desktop)| desktop);
    PALETTES
        .iter()
        .enumerate()
        .find(|(_, p)| p.id.eq_ignore_ascii_case(needle))
}

/// Deterministically maps a workspace directory path to one of 8 pleasant accent colors.
pub fn folder_color_hex(cwd: &str) -> u32 {
    let normalized = cwd.trim_end_matches('/');
    // FNV-1a 64-bit hash for stable, uniform color selection across runs
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in normalized.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    FOLDER_DOT_PALETTE[(hash as usize) % FOLDER_DOT_PALETTE.len()]
}

/// Vertical spacing density for transcripts and lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
    Tight,
}

impl Density {
    pub const ALL: &'static [Density] = &[Density::Comfortable, Density::Compact, Density::Tight];

    pub fn label(self) -> &'static str {
        match self {
            Self::Comfortable => "Comfortable",
            Self::Compact => "Compact",
            Self::Tight => "Tight",
        }
    }

    pub fn gap_scale(self) -> f32 {
        match self {
            Self::Comfortable => 1.0,
            Self::Compact => 0.78,
            Self::Tight => 0.58,
        }
    }
}

/// Maximum reading column width for the transcript pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColumnWidth {
    #[default]
    Comfortable,
    Wide,
    Full,
}

impl ColumnWidth {
    pub const ALL: &'static [ColumnWidth] = &[
        ColumnWidth::Comfortable,
        ColumnWidth::Wide,
        ColumnWidth::Full,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Comfortable => "Comfortable",
            Self::Wide => "Wide",
            Self::Full => "Full",
        }
    }

    pub fn max_px(self) -> Option<f32> {
        match self {
            Self::Comfortable => Some(820.0),
            Self::Wide => Some(1080.0),
            Self::Full => None,
        }
    }
}

/// How assistant thinking/reasoning blocks are displayed by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThinkingMode {
    Off,
    #[default]
    Folded,
    Open,
}

impl ThinkingMode {
    pub const ALL: &'static [ThinkingMode] = &[
        ThinkingMode::Off,
        ThinkingMode::Folded,
        ThinkingMode::Open,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Folded => "Folded",
            Self::Open => "Open",
        }
    }
}

// ─── Server themes (`GET /api/themes`) ───────────────────────────────────────────

/// The theme folder that carries the web app's own look. It has a stylesheet and no colors.
pub const BASE_SERVER_THEME: &str = "pocket";

/// The fonts of a server theme, as Appearance shows them (`ThemeTypography` in `src/server/themes.ts`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerThemeTypography {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sans: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mono: Option<String>,
    #[serde(default)]
    pub ligatures: bool,
    /// The families that the theme's own stylesheets set, without the Appearance override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<ServerThemeOwnFonts>,
}

/// The font families that a theme's own stylesheets set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerThemeOwnFonts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sans: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mono: Option<String>,
}

/// One server theme folder, as `GET /api/themes` and `hello.themes` list it (`ThemeInfo` in
/// `src/server/themes.ts`).
///
/// Local model for the palette mapping. The protocol crate owns the wire type; [`ServerTheme::from_wire`]
/// converts any wire type that serializes to the same JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerTheme {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The theme comes with the app (`web/themes/`): it cannot be changed or removed.
    #[serde(default)]
    pub built_in: bool,
    /// The stylesheet URLs. Empty for a theme of colors only.
    #[serde(default)]
    pub css: Vec<String>,
    /// The palette by `colors.toml` keys, when the theme has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<HashMap<String, String>>,
    /// The light half of a pair (`colors-light.toml`). The server sets its `mode` to `light`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors_light: Option<HashMap<String, String>>,
    /// The font files to preload.
    #[serde(default)]
    pub fonts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typography: Option<ServerThemeTypography>,
    /// Changes when a file of the theme changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    /// Why the theme is not as its files are. The server sends it to the owner only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// The theme has a good version and can be chosen. A missing field means `false`, as in the web app.
    #[serde(default)]
    pub usable: bool,
    /// The `--o-*` tokens that the theme's stylesheets set at `:root` (X-35), in file order. The web
    /// app's theme layer beats its palette layer, so these win over the `colors.toml` values. The
    /// desktop reads them from the stylesheets ([`parse_css_tokens`]); the wire never carries them.
    #[serde(skip)]
    pub css_tokens: CssTokens,
}

/// `--o-*` tokens of a stylesheet, as `(token, value)` in file order ([`parse_css_tokens`]).
pub type CssTokens = Vec<(String, String)>;

/// The body of `GET /api/themes`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerThemeList {
    #[serde(default)]
    pub themes: Vec<ServerTheme>,
}

/// Which half of a palette pair a palette id names (`<id>`, `<id>@dark`, `<id>@light`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeHalf {
    /// No half: a pair follows the system's light or dark setting.
    #[default]
    Auto,
    Dark,
    Light,
}

impl ThemeHalf {
    pub fn suffix(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Dark => Some("dark"),
            Self::Light => Some("light"),
        }
    }
}

/// Splits a palette id into its theme folder id and half. Returns `None` for a half other than
/// `dark` or `light`, which the server does not offer.
pub fn split_palette_id(palette_id: &str) -> Option<(&str, ThemeHalf)> {
    match palette_id.split_once('@') {
        None => Some((palette_id, ThemeHalf::Auto)),
        Some((base, "dark")) => Some((base, ThemeHalf::Dark)),
        Some((base, "light")) => Some((base, ThemeHalf::Light)),
        Some(_) => None,
    }
}

impl ServerTheme {
    /// Converts a wire type (such as `pp_protocol::types::ThemeInfo` of `hello.themes`) that serializes
    /// to the JSON shape of `GET /api/themes`.
    pub fn from_wire<T: Serialize>(wire: &T) -> Option<Self> {
        let mut value = serde_json::to_value(wire).ok()?;
        // A wire field that is `None` serializes as `null`: drop it, so the field takes its default.
        if let serde_json::Value::Object(map) = &mut value {
            map.retain(|_, field| !field.is_null());
        }
        serde_json::from_value(value).ok()
    }

    /// The theme offers a palette (web `folderColors`: usable and with colors).
    pub fn has_palette(&self) -> bool {
        self.usable && self.colors.is_some()
    }

    /// The theme has a dark and a light palette.
    pub fn is_pair(&self) -> bool {
        self.colors_light.is_some()
    }

    /// The theme has colors and no stylesheet: Appearance shows it under Colors only (web `colorsOnly`).
    pub fn is_colors_only(&self) -> bool {
        self.css.is_empty() && self.colors.is_some() && self.usable
    }

    /// The palette ids that this theme adds to the Colors list (web `folderPaletteIds`).
    pub fn palette_ids(&self) -> Vec<String> {
        if !self.has_palette() || self.id == BASE_SERVER_THEME {
            return Vec::new();
        }
        if self.is_pair() {
            vec![
                self.id.clone(),
                format!("{}@dark", self.id),
                format!("{}@light", self.id),
            ]
        } else {
            vec![self.id.clone()]
        }
    }

    /// The desktop look that suits this theme's palette.
    pub fn look_hint(&self) -> ThemeLook {
        ThemeLook::from_id(&self.id).unwrap_or_default()
    }

    /// Maps one half of this theme's palette to a desktop [`Palette`] (web `folderColors` and
    /// `themeVars`). The desktop turns it into a `PocketPaletteSpec` with
    /// `theme_kit::palette_spec_from_palette`, field by field.
    ///
    /// `system_light` is the system's light or dark setting. Only [`ThemeHalf::Auto`] on a pair reads it.
    /// Returns `None` when the theme is not usable or has no colors (a look of stylesheets only, such as
    /// `pocket`: the colors in use then stay as they are).
    pub fn palette(&self, half: ThemeHalf, system_light: bool) -> Option<Palette> {
        if !self.has_palette() {
            return None;
        }
        let dark_colors = self.colors.as_ref()?;
        let light = self.colors_light.is_some()
            && (half == ThemeHalf::Light || (half == ThemeHalf::Auto && system_light));
        let colors = if light {
            self.colors_light.as_ref()?
        } else {
            dark_colors
        };
        let theme_name = if self.name.trim().is_empty() {
            self.id.as_str()
        } else {
            self.name.trim()
        };
        let (id, name) = match (half.suffix(), self.is_pair()) {
            (Some(suffix), true) => (
                format!("{}@{suffix}", self.id),
                format!("{theme_name} · {suffix}"),
            ),
            (Some(suffix), false) => (format!("{}@{suffix}", self.id), theme_name.to_string()),
            (None, _) => (self.id.clone(), theme_name.to_string()),
        };
        let mut vars = ThemeVars::from_colors(colors);
        for (token, value) in &self.css_tokens {
            vars.set(token, value);
        }
        Some(Palette::from_theme_vars(
            id,
            name,
            &vars,
            colors_mode_is_light(colors),
            self.look_hint(),
        ))
    }

    /// The name to show: the server's name, or the id when the name is empty.
    pub fn display_name(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.id
        } else {
            self.name.trim()
        }
    }

    /// The stylesheets to read for `--o-*` tokens: only the server's own theme files (the `themes/` path).
    pub fn stylesheet_paths(&self) -> Vec<String> {
        self.css
            .iter()
            .filter(|path| {
                path.strip_prefix('/')
                    .is_some_and(|rest| rest.starts_with("themes/"))
                    && !path.contains("..")
            })
            .cloned()
            .collect()
    }
}

/// Converts the server's theme list (`hello.themes` or the `themes` event) and keeps the stylesheet
/// tokens read before for each theme whose id and `rev` did not change.
pub fn server_themes_from_wire(
    before: Option<Vec<ServerTheme>>,
    wire: &[pp_protocol::types::ThemeInfo],
) -> Vec<ServerTheme> {
    let before = before.unwrap_or_default();
    wire.iter()
        .filter_map(ServerTheme::from_wire)
        .map(|mut theme| {
            if let Some(old) = before
                .iter()
                .find(|old| old.id == theme.id && old.rev == theme.rev)
            {
                theme.css_tokens = old.css_tokens.clone();
            }
            theme
        })
        .collect()
}

/// Reads the `--o-*` declarations of the top-level `:root` and `html` rules of a stylesheet (X-35), as
/// the web app's theme layer sets them over the palette layer. Rules inside an at-rule (`@media`) and
/// other selectors do not count. Only tokens of [`ThemeVars::TOKENS`] with a value that
/// [`parse_palette_hex`] reads are kept; a later one wins over an earlier one when applied in order.
pub fn parse_css_tokens(css: &str) -> CssTokens {
    let mut clean = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        clean.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    clean.push_str(rest);

    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut selector_start = 0usize;
    let mut body_start = 0usize;
    let mut top_selector = String::new();
    for (at, ch) in clean.char_indices() {
        match ch {
            '{' => {
                if depth == 0 {
                    top_selector = clean[selector_start..at].trim().to_string();
                    body_start = at + 1;
                }
                depth += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let root = top_selector
                        .split(',')
                        .any(|sel| matches!(sel.trim(), ":root" | "html"));
                    if root {
                        for decl in clean[body_start..at].split(';') {
                            let Some((name, value)) = decl.split_once(':') else {
                                continue;
                            };
                            let name = name.trim();
                            let value = value.trim().trim_end_matches("!important").trim();
                            if ThemeVars::TOKENS.contains(&name) && parse_palette_hex(value).is_some()
                            {
                                out.push((name.to_string(), value.to_string()));
                            }
                        }
                    }
                    selector_start = at + 1;
                }
            }
            ';' if depth == 0 => selector_start = at + 1,
            _ => {}
        }
    }
    out
}

/// The owner's default theme and colors for people who chose none (`server.themeDefault` of `hello`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeDefault {
    /// The theme folder id (`pocket`, `lantern`, or one of the owner's).
    pub look: String,
    /// The palette id, in the web app's ids (`pocket-neutral`, `<folder>@light`, `desktop`).
    pub colors: String,
}

/// Reads `themeDefault` from the extra fields of `hello.server`. `None` when the owner set none.
pub fn theme_default_of(extra: &HashMap<String, serde_json::Value>) -> Option<ThemeDefault> {
    extra
        .get("themeDefault")
        .filter(|value| !value.is_null())
        .and_then(|value| serde_json::from_value(value.clone()).ok())
}

/// The web app's id of a palette id: a desktop-only id of [`WEB_PALETTE_IDS`] becomes the web id;
/// every other id stays as it is.
pub fn web_palette_id(id: &str) -> &str {
    WEB_PALETTE_IDS
        .iter()
        .find(|(_, desktop)| *desktop == id)
        .map_or(id, |(web, _)| web)
}

/// The fonts that Appearance offers a theme (`TEXT_FONTS` of `web/sheets/appearance.js`, from
/// `THEME_FONTS` of `src/server/themes.ts`): the CSS family, and its name in the menu. As on the web,
/// the text menu also offers the code fonts.
pub const THEME_TEXT_FONTS: [(&str, &str); 8] = [
    ("Pocket Sans", "Geist"),
    ("Pocket Inter", "Inter"),
    ("system-ui", "System Sans"),
    ("Pocket Mono", "JetBrains Mono"),
    ("Pocket Fira Code", "Fira Code"),
    ("Pocket IBM Plex Mono", "IBM Plex Mono"),
    ("Pocket Iosevka", "Iosevka"),
    ("ui-monospace", "System Mono"),
];

/// The fonts that Appearance offers a theme for code (`CODE_FONTS` of `web/sheets/appearance.js`).
pub const THEME_CODE_FONTS: [(&str, &str); 5] = [
    ("Pocket Mono", "JetBrains Mono"),
    ("Pocket Fira Code", "Fira Code"),
    ("Pocket IBM Plex Mono", "IBM Plex Mono"),
    ("Pocket Iosevka", "Iosevka"),
    ("ui-monospace", "System Mono"),
];

/// A font's name in the menu by its CSS family (web `fontName`): a family not in `fonts` shows as
/// itself, and no family shows the first font of the list.
pub fn theme_font_name<'a>(fonts: &'a [(&'a str, &'a str)], family: Option<&'a str>) -> &'a str {
    match family {
        Some(family) => fonts
            .iter()
            .find(|(css, _)| *css == family)
            .map_or(family, |(_, name)| name),
        None => fonts.first().map_or("", |(_, name)| name),
    }
}

/// Finds the palette that a palette id names in a server theme list (web `paletteOf` for a theme folder id:
/// `<id>`, `<id>@dark`, or `<id>@light`). Returns `None` when no usable theme with colors has that id: the
/// caller keeps its fallback palette, as the web app does.
pub fn server_palette(
    themes: &[ServerTheme],
    palette_id: &str,
    system_light: bool,
) -> Option<Palette> {
    let (base, half) = split_palette_id(palette_id.trim())?;
    themes
        .iter()
        .find(|theme| theme.id == base && theme.has_palette())?
        .palette(half, system_light)
}

/// Every palette id that the server's themes add to the Colors list, in the server's order.
pub fn server_palette_ids(themes: &[ServerTheme]) -> Vec<String> {
    themes.iter().flat_map(ServerTheme::palette_ids).collect()
}

/// The palette is light (web `modeOf`): `mode = "light"` in its colors. Any other or no mode is dark.
pub fn colors_mode_is_light(colors: &HashMap<String, String>) -> bool {
    colors
        .get("mode")
        .is_some_and(|mode| mode.trim().eq_ignore_ascii_case("light"))
}

/// Parses a palette value as the web app accepts it: `#rgb`, `#rgba`, `#rrggbb`, or `#rrggbbaa`.
/// The alpha is dropped. `rgb(…)`, gradients, and other values return `None`, so the token falls back.
pub fn parse_palette_hex(raw: &str) -> Option<u32> {
    let hex = raw.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 | 4 => {
            let digit = |i: usize| u32::from_str_radix(&hex[i..=i], 16).ok().map(|d| d * 17);
            Some((digit(0)? << 16) | (digit(1)? << 8) | digit(2)?)
        }
        6 | 8 => u32::from_str_radix(&hex[..6], 16).ok(),
        _ => None,
    }
}

/// The palette's CSS tokens (`--o-*`), as `themeVars` in `web/theme.js` sets them from a `colors.toml`
/// palette. All other colors of the web app mix from these tokens.
///
/// | CSS token | `colors.toml` keys, in order | Fallback | Palette slot |
/// |---|---|---|---|
/// | `--o-bg` | `background` | `#1a1b26` | `bg` |
/// | `--o-bg-dark` | `dark_background` | `--o-bg` | `bg_dark` |
/// | `--o-bg-darker` | `darker_background`, `dark_background` | `--o-bg` | `bg_darker` |
/// | `--o-bg-light` | `lighter_background` | `--o-bg` | `bg_light` |
/// | `--o-fg` | `foreground` | `#a9b1d6` | `fg` |
/// | `--o-fg-dim` | `dark_foreground`, `muted` | `--o-fg` | `fg_dim` |
/// | `--o-fg-light` | `light_foreground` | `--o-fg` | none |
/// | `--o-fg-bright` | `bright_foreground` | `--o-fg` | `fg_bright` |
/// | `--o-accent` | `accent`, `blue` | `--o-fg` | `accent` |
/// | `--o-selection` | `selection`, `lighter_background` | `--o-accent` | `selection` |
/// | `--o-red` | `red` | `#f7768e` | `red` |
/// | `--o-yellow` | `yellow`, `bright_yellow` | `#e0af68` | `yellow` |
/// | `--o-orange` | `orange`, `bright_yellow`, `yellow` | `#ff9e64` | `brand` (`--brand` in `web/style.css`) |
/// | `--o-green` | `green` | `#9ece6a` | `green` |
/// | `--o-cyan` | `cyan` | `#7dcfff` | `cyan` |
/// | `--o-blue` | `blue`, `accent` | `--o-accent` | `blue` |
/// | `--o-magenta` | `magenta` | `#bb9af7` | `magenta` |
///
/// A value counts only when [`parse_palette_hex`] reads it; otherwise the next key or the fallback applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ThemeVars {
    pub bg: u32,
    pub bg_dark: u32,
    pub bg_darker: u32,
    pub bg_light: u32,
    pub fg: u32,
    pub fg_dim: u32,
    pub fg_light: u32,
    pub fg_bright: u32,
    pub accent: u32,
    pub selection: u32,
    pub red: u32,
    pub yellow: u32,
    pub orange: u32,
    pub green: u32,
    pub cyan: u32,
    pub blue: u32,
    pub magenta: u32,
}

impl ThemeVars {
    /// The CSS token names, in the order of `themeVars`.
    pub const TOKENS: [&'static str; 17] = [
        "--o-bg",
        "--o-bg-dark",
        "--o-bg-darker",
        "--o-bg-light",
        "--o-fg",
        "--o-fg-dim",
        "--o-fg-light",
        "--o-fg-bright",
        "--o-accent",
        "--o-selection",
        "--o-red",
        "--o-yellow",
        "--o-orange",
        "--o-green",
        "--o-cyan",
        "--o-blue",
        "--o-magenta",
    ];

    /// Computes the tokens from a `colors.toml` palette (port of `themeVars` in `web/theme.js`).
    pub fn from_colors(colors: &HashMap<String, String>) -> Self {
        let pick = |keys: &[&str]| -> Option<u32> {
            keys.iter()
                .filter_map(|key| colors.get(*key))
                .find_map(|raw| parse_palette_hex(raw))
        };
        let bg = pick(&["background"]).unwrap_or(0x1a1b26);
        let fg = pick(&["foreground"]).unwrap_or(0xa9b1d6);
        let accent = pick(&["accent", "blue"]).unwrap_or(fg);
        Self {
            bg,
            bg_dark: pick(&["dark_background"]).unwrap_or(bg),
            bg_darker: pick(&["darker_background", "dark_background"]).unwrap_or(bg),
            bg_light: pick(&["lighter_background"]).unwrap_or(bg),
            fg,
            fg_dim: pick(&["dark_foreground", "muted"]).unwrap_or(fg),
            fg_light: pick(&["light_foreground"]).unwrap_or(fg),
            fg_bright: pick(&["bright_foreground"]).unwrap_or(fg),
            accent,
            selection: pick(&["selection", "lighter_background"]).unwrap_or(accent),
            red: pick(&["red"]).unwrap_or(0xf7768e),
            yellow: pick(&["yellow", "bright_yellow"]).unwrap_or(0xe0af68),
            orange: pick(&["orange", "bright_yellow", "yellow"]).unwrap_or(0xff9e64),
            green: pick(&["green"]).unwrap_or(0x9ece6a),
            cyan: pick(&["cyan"]).unwrap_or(0x7dcfff),
            blue: pick(&["blue", "accent"]).unwrap_or(accent),
            magenta: pick(&["magenta"]).unwrap_or(0xbb9af7),
        }
    }

    /// The value of one CSS token by name (`--o-bg`), or `None` for a name not in [`Self::TOKENS`].
    pub fn get(&self, token: &str) -> Option<u32> {
        self.slot(token).copied()
    }

    /// Sets one CSS token from a CSS value, as a theme stylesheet can (`--o-accent: #d0a463`).
    /// Returns `false` and changes nothing when the name or the value is not one the palette reads.
    pub fn set(&mut self, token: &str, raw: &str) -> bool {
        match (parse_palette_hex(raw), self.slot_mut(token)) {
            (Some(value), Some(slot)) => {
                *slot = value;
                true
            }
            _ => false,
        }
    }

    fn slot(&self, token: &str) -> Option<&u32> {
        Some(match token {
            "--o-bg" => &self.bg,
            "--o-bg-dark" => &self.bg_dark,
            "--o-bg-darker" => &self.bg_darker,
            "--o-bg-light" => &self.bg_light,
            "--o-fg" => &self.fg,
            "--o-fg-dim" => &self.fg_dim,
            "--o-fg-light" => &self.fg_light,
            "--o-fg-bright" => &self.fg_bright,
            "--o-accent" => &self.accent,
            "--o-selection" => &self.selection,
            "--o-red" => &self.red,
            "--o-yellow" => &self.yellow,
            "--o-orange" => &self.orange,
            "--o-green" => &self.green,
            "--o-cyan" => &self.cyan,
            "--o-blue" => &self.blue,
            "--o-magenta" => &self.magenta,
            _ => return None,
        })
    }

    fn slot_mut(&mut self, token: &str) -> Option<&mut u32> {
        Some(match token {
            "--o-bg" => &mut self.bg,
            "--o-bg-dark" => &mut self.bg_dark,
            "--o-bg-darker" => &mut self.bg_darker,
            "--o-bg-light" => &mut self.bg_light,
            "--o-fg" => &mut self.fg,
            "--o-fg-dim" => &mut self.fg_dim,
            "--o-fg-light" => &mut self.fg_light,
            "--o-fg-bright" => &mut self.fg_bright,
            "--o-accent" => &mut self.accent,
            "--o-selection" => &mut self.selection,
            "--o-red" => &mut self.red,
            "--o-yellow" => &mut self.yellow,
            "--o-orange" => &mut self.orange,
            "--o-green" => &mut self.green,
            "--o-cyan" => &mut self.cyan,
            "--o-blue" => &mut self.blue,
            "--o-magenta" => &mut self.magenta,
            _ => return None,
        })
    }
}

impl Palette {
    /// Maps the CSS tokens of a server palette to the desktop palette slots (see the table on
    /// [`ThemeVars`]). `--o-fg-light` has no slot and is not used.
    pub fn from_theme_vars(
        id: impl Into<String>,
        name: impl Into<String>,
        vars: &ThemeVars,
        is_light: bool,
        look_hint: ThemeLook,
    ) -> Palette {
        Palette {
            id: id.into(),
            name: name.into(),
            is_light,
            look_hint,
            bg: vars.bg,
            bg_dark: vars.bg_dark,
            bg_darker: vars.bg_darker,
            bg_light: vars.bg_light,
            fg: vars.fg,
            fg_dim: vars.fg_dim,
            fg_bright: vars.fg_bright,
            accent: vars.accent,
            brand: vars.orange,
            selection: vars.selection,
            red: vars.red,
            yellow: vars.yellow,
            green: vars.green,
            cyan: vars.cyan,
            blue: vars.blue,
            magenta: vars.magenta,
        }
    }
}

#[cfg(test)]
mod server_theme_tests {
    use super::*;

    /// The real body of `GET /api/themes` (owner view) from the web app's `Themes.list(true)` at pi-pocket
    /// `397d627e`: the built-in `web/themes/lantern` and `web/themes/pocket` folders, and owner folders
    /// made from `web/themes.js` palettes (`catppuccin` with `catppuccin-latte` as its light half, and
    /// `flexoki-light` alone as `colors-light.toml` in `paper-light`, as the server reserves the palette ids of
    /// `web/themes.js`), a folder whose `colors.toml` has no foreground, and a stylesheet theme with fonts.
    const THEMES_JSON: &str = r##"
{"themes": [
  {
    "id": "lantern",
    "name": "Lantern",
    "description": "Calm and dark for long reading: warm brown-grey, warm off-white text, and a muted amber accent. One readable column and quiet tool calls.",
    "author": "Pi Pocket",
    "builtIn": true,
    "css": ["/themes/lantern/dAoEUSs9TcwI/theme.css"],
    "colors": {
        "mode": "dark", "accent": "#d0a463", "selection": "#3a3125",
        "background": "#211e1b", "dark_background": "#1b1816", "darker_background": "#171412",
        "lighter_background": "#2a2622", "foreground": "#ddd3c4", "dark_foreground": "#8a8073",
        "light_foreground": "#e2d9cb", "bright_foreground": "#ebe3d6", "red": "#d98a7c",
        "yellow": "#d8b46a", "orange": "#d69a6a", "green": "#a3b58c",
        "cyan": "#8fb5ad", "blue": "#8fa8c8", "magenta": "#c49ab5"
    },
    "fonts": [],
    "typography": {"ligatures": false},
    "rev": "dAoEUSs9TcwI",
    "usable": true
  },
  {
    "id": "pocket",
    "name": "Pocket",
    "description": "Rounded panels, your messages on the right, and a floating message box. Pocket neutral uses coral for primary actions and blue for links and keyboard focus.",
    "author": "Pi Pocket",
    "builtIn": true,
    "css": ["/themes/pocket/hHtopZnHZfiS/theme.css"],
    "fonts": [],
    "rev": "hHtopZnHZfiS",
    "usable": true
  },
  {
    "id": "broken",
    "name": "broken",
    "builtIn": false,
    "css": [],
    "fonts": [],
    "problem": "colors.toml has no background or no foreground",
    "usable": false
  },
  {
    "id": "catppuccin-pair",
    "name": "catppuccin-pair",
    "builtIn": false,
    "css": [],
    "colors": {
        "mode": "dark", "accent": "#89b4fa", "selection": "#45475a",
        "muted": "#585b70", "background": "#1e1e2e", "dark_background": "#161622",
        "darker_background": "#101019", "lighter_background": "#313244", "foreground": "#cdd6f4",
        "dark_foreground": "#6c7086", "light_foreground": "#bac2de", "bright_foreground": "#cdd6f4",
        "red": "#f38ba8", "yellow": "#f9e2af", "orange": "#f6b6ab",
        "green": "#a6e3a1", "cyan": "#94e2d5", "blue": "#89b4fa",
        "magenta": "#f5c2e7", "bright_yellow": "#f9e2af"
    },
    "colorsLight": {
        "mode": "light", "accent": "#1e66f5", "selection": "#ccd0da",
        "muted": "#acb0be", "background": "#eff1f5", "dark_background": "#e3e4e8",
        "darker_background": "#d7d8dc", "lighter_background": "#dce0e8", "foreground": "#4c4f69",
        "dark_foreground": "#9ca0b0", "light_foreground": "#5c5f77", "bright_foreground": "#4c4f69",
        "red": "#d20f39", "yellow": "#df8e1d", "orange": "#d84e2b",
        "green": "#40a02b", "cyan": "#179299", "blue": "#1e66f5",
        "magenta": "#ea76cb", "bright_yellow": "#df8e1d"
    },
    "fonts": [],
    "typography": {"ligatures": false},
    "rev": "PCdsJdNr6vBk",
    "usable": true
  },
  {
    "id": "paper-light",
    "name": "paper-light",
    "builtIn": false,
    "css": [],
    "colors": {
        "mode": "light", "accent": "#205ea6", "selection": "#cecdc3",
        "muted": "#b7b5ac", "background": "#fffcf0", "dark_background": "#f2efe4",
        "darker_background": "#e5e2d8", "lighter_background": "#e6e4d9", "foreground": "#100f0f",
        "dark_foreground": "#878580", "light_foreground": "#403e3c", "bright_foreground": "#100f0f",
        "red": "#d14d41", "yellow": "#d0a215", "orange": "#d0772b",
        "green": "#879a39", "cyan": "#3aa99f", "blue": "#205ea6",
        "magenta": "#ce5d97", "bright_yellow": "#d0a215"
    },
    "fonts": [],
    "typography": {"ligatures": false},
    "rev": "8MXGHq0Fizj-",
    "usable": true
  },
  {
    "id": "reader",
    "name": "Reader",
    "version": "1.2.0",
    "builtIn": false,
    "css": ["/themes/reader/bmx0c1NgwGkC/theme.css"],
    "fonts": ["/fonts/InterVariable.woff2", "/fonts/FiraCode-VF.woff2"],
    "typography": {"sans": "Pocket Inter", "mono": "Pocket Fira Code", "ligatures": false, "own": {"sans": "Pocket Inter", "mono": "Pocket Fira Code"}},
    "rev": "bmx0c1NgwGkC",
    "usable": true
  }
]}"##;

    fn list() -> Vec<ServerTheme> {
        serde_json::from_str::<ServerThemeList>(THEMES_JSON)
            .expect("the server's theme list parses")
            .themes
    }

    fn theme(id: &str) -> ServerTheme {
        list()
            .into_iter()
            .find(|t| t.id == id)
            .expect("theme in fixture")
    }

    fn colors(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn server_theme_list_parses_every_field() {
        let themes = list();
        let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "lantern",
                "pocket",
                "broken",
                "catppuccin-pair",
                "paper-light",
                "reader"
            ]
        );

        let lantern = &themes[0];
        assert!(lantern.built_in && lantern.usable);
        assert_eq!(lantern.author.as_deref(), Some("Pi Pocket"));
        assert_eq!(lantern.css.len(), 1);
        assert_eq!(lantern.rev.as_deref(), Some("dAoEUSs9TcwI"));
        assert_eq!(lantern.colors.as_ref().map(HashMap::len), Some(18));

        let broken = &themes[2];
        assert!(!broken.usable);
        assert!(
            broken
                .problem
                .as_deref()
                .unwrap_or_default()
                .contains("no foreground")
        );

        let reader = &themes[5];
        assert_eq!(reader.version.as_deref(), Some("1.2.0"));
        assert_eq!(reader.fonts.len(), 2);
        let typography = reader.typography.as_ref().expect("typography");
        assert_eq!(typography.sans.as_deref(), Some("Pocket Inter"));
        assert_eq!(typography.mono.as_deref(), Some("Pocket Fira Code"));
        assert_eq!(
            typography.own.as_ref().and_then(|own| own.mono.as_deref()),
            Some("Pocket Fira Code")
        );
    }

    #[test]
    fn lantern_colors_map_token_by_token() {
        let pal = theme("lantern")
            .palette(ThemeHalf::Auto, true)
            .expect("palette");
        assert_eq!(pal.id, "lantern");
        assert_eq!(pal.name, "Lantern");
        assert!(!pal.is_light, "mode = dark wins over a light system");
        assert_eq!(pal.look_hint, ThemeLook::Lantern);
        assert_eq!(
            (pal.bg, pal.bg_dark, pal.bg_darker, pal.bg_light),
            (0x211e1b, 0x1b1816, 0x171412, 0x2a2622)
        );
        assert_eq!(
            (pal.fg, pal.fg_dim, pal.fg_bright),
            (0xddd3c4, 0x8a8073, 0xebe3d6)
        );
        assert_eq!(
            (pal.accent, pal.selection, pal.brand),
            (0xd0a463, 0x3a3125, 0xd69a6a)
        );
        assert_eq!(
            (
                pal.red,
                pal.yellow,
                pal.green,
                pal.cyan,
                pal.blue,
                pal.magenta
            ),
            (0xd98a7c, 0xd8b46a, 0xa3b58c, 0x8fb5ad, 0x8fa8c8, 0xc49ab5)
        );
    }

    #[test]
    fn stylesheet_only_and_unusable_themes_give_no_palette() {
        let themes = list();
        for id in ["pocket", "broken", "reader"] {
            let t = themes.iter().find(|t| t.id == id).unwrap();
            assert_eq!(t.palette(ThemeHalf::Auto, false), None, "{id}");
            assert!(t.palette_ids().is_empty(), "{id}");
            assert!(!t.is_colors_only(), "{id}");
            assert_eq!(server_palette(&themes, id, false), None, "{id}");
        }
        assert_eq!(server_palette(&themes, "missing", false), None);
        assert_eq!(
            server_palette(&themes, "catppuccin-pair@sepia", false),
            None
        );
    }

    #[test]
    fn pair_follows_the_system_or_the_named_half() {
        let themes = list();
        let pair = theme("catppuccin-pair");
        assert!(pair.is_pair() && pair.is_colors_only());
        assert_eq!(
            pair.palette_ids(),
            [
                "catppuccin-pair",
                "catppuccin-pair@dark",
                "catppuccin-pair@light"
            ]
        );

        let dark = server_palette(&themes, "catppuccin-pair", false).unwrap();
        assert!(!dark.is_light);
        assert_eq!(
            (dark.id.as_str(), dark.name.as_str()),
            ("catppuccin-pair", "catppuccin-pair")
        );
        assert_eq!(
            (dark.bg, dark.fg_dim, dark.brand),
            (0x1e1e2e, 0x6c7086, 0xf6b6ab)
        );

        let auto_light = server_palette(&themes, "catppuccin-pair", true).unwrap();
        assert!(auto_light.is_light);
        assert_eq!(
            (auto_light.bg, auto_light.accent, auto_light.brand),
            (0xeff1f5, 0x1e66f5, 0xd84e2b)
        );
        assert_eq!(auto_light.look_hint, ThemeLook::Pocket);

        let named_light = server_palette(&themes, "catppuccin-pair@light", false).unwrap();
        assert_eq!(named_light.id, "catppuccin-pair@light");
        assert_eq!(named_light.name, "catppuccin-pair · light");
        assert_eq!(named_light.bg, auto_light.bg);

        let named_dark = server_palette(&themes, "catppuccin-pair@dark", true).unwrap();
        assert_eq!(named_dark.name, "catppuccin-pair · dark");
        assert_eq!(named_dark.bg, dark.bg);
        assert!(!named_dark.is_light);
    }

    #[test]
    fn light_only_theme_is_light_by_the_server_mode() {
        let themes = list();
        let paper = server_palette(&themes, "paper-light", false).unwrap();
        assert!(paper.is_light);
        assert_eq!(
            (paper.bg, paper.fg, paper.accent),
            (0xfffcf0, 0x100f0f, 0x205ea6)
        );
        assert_eq!(theme("paper-light").palette_ids(), ["paper-light"]);
        assert_eq!(
            server_palette_ids(&themes),
            [
                "lantern",
                "catppuccin-pair",
                "catppuccin-pair@dark",
                "catppuccin-pair@light",
                "paper-light"
            ]
        );
    }

    #[test]
    fn web_pocket_neutral_palette_maps_to_the_desktop_pocket_palette() {
        // `pocket-neutral` of `web/themes.js`: the same tokens as the desktop's built-in `pocket-dark`.
        let web = colors(&[
            ("mode", "dark"),
            ("accent", "#7aa6e0"),
            ("selection", "#262d3a"),
            ("muted", "#8991a1"),
            ("background", "#14161b"),
            ("dark_background", "#0f1116"),
            ("darker_background", "#0a0b0f"),
            ("lighter_background", "#1e222a"),
            ("foreground", "#dce1ea"),
            ("dark_foreground", "#8991a1"),
            ("light_foreground", "#e8ecf4"),
            ("bright_foreground", "#f6f8fc"),
            ("red", "#ed7282"),
            ("yellow", "#e5b869"),
            ("orange", "#ff7a5c"),
            ("green", "#78c896"),
            ("cyan", "#6dc4c0"),
            ("blue", "#7aa6e0"),
            ("magenta", "#b896e8"),
            ("bright_yellow", "#e5b869"),
        ]);
        let desktop = Palette::from(palette_by_id("pocket-dark").unwrap().1);
        let mapped = Palette::from_theme_vars(
            desktop.id.clone(),
            desktop.name.clone(),
            &ThemeVars::from_colors(&web),
            colors_mode_is_light(&web),
            ThemeLook::Pocket,
        );
        assert_eq!(mapped, desktop);
    }

    #[test]
    fn missing_tokens_fall_back_as_in_the_web_app() {
        let vars = ThemeVars::from_colors(&colors(&[
            ("background", "#101010"),
            ("foreground", "#e0e0e0"),
        ]));
        assert_eq!(
            (vars.bg_dark, vars.bg_darker, vars.bg_light),
            (0x101010, 0x101010, 0x101010)
        );
        assert_eq!(
            (vars.fg_dim, vars.fg_light, vars.fg_bright),
            (0xe0e0e0, 0xe0e0e0, 0xe0e0e0)
        );
        assert_eq!(
            (vars.accent, vars.selection, vars.blue),
            (0xe0e0e0, 0xe0e0e0, 0xe0e0e0)
        );
        assert_eq!(
            (
                vars.red,
                vars.yellow,
                vars.orange,
                vars.green,
                vars.cyan,
                vars.magenta
            ),
            (0xf7768e, 0xe0af68, 0xff9e64, 0x9ece6a, 0x7dcfff, 0xbb9af7)
        );

        let empty = ThemeVars::from_colors(&HashMap::new());
        assert_eq!(
            (empty.bg, empty.fg, empty.accent),
            (0x1a1b26, 0xa9b1d6, 0xa9b1d6)
        );

        // Second keys in the web order.
        let second = ThemeVars::from_colors(&colors(&[
            ("dark_background", "#202020"),
            ("muted", "#777777"),
            ("blue", "#3355ff"),
            ("lighter_background", "#303030"),
            ("bright_yellow", "#ffcc00"),
        ]));
        assert_eq!(
            (second.bg_darker, second.fg_dim, second.accent),
            (0x202020, 0x777777, 0x3355ff)
        );
        assert_eq!(
            (second.selection, second.yellow, second.orange),
            (0x303030, 0xffcc00, 0xffcc00)
        );
        let third =
            ThemeVars::from_colors(&colors(&[("accent", "#123456"), ("yellow", "#aabb00")]));
        assert_eq!(
            (third.blue, third.orange, third.selection),
            (0x123456, 0xaabb00, 0x123456)
        );
    }

    #[test]
    fn only_hex_values_count() {
        assert_eq!(parse_palette_hex("#abc"), Some(0xaabbcc));
        assert_eq!(parse_palette_hex("#abcd"), Some(0xaabbcc));
        assert_eq!(parse_palette_hex(" #A1B2C3 "), Some(0xa1b2c3));
        assert_eq!(parse_palette_hex("#a1b2c380"), Some(0xa1b2c3));
        for bad in [
            "#12345",
            "#1234567",
            "a1b2c3",
            "rgb(1, 2, 3)",
            "#aaa #bbb 45deg",
            "#ggg",
            "#ÿÿÿ",
            "",
        ] {
            assert_eq!(parse_palette_hex(bad), None, "{bad}");
        }
        // A value the web app skips falls through to the next key.
        let vars = ThemeVars::from_colors(&colors(&[
            ("background", "rgb(1, 2, 3)"),
            ("accent", "#aaa #bbb 45deg"),
            ("blue", "#0000ff"),
        ]));
        assert_eq!((vars.bg, vars.accent), (0x1a1b26, 0x0000ff));
    }

    #[test]
    fn mode_is_light_only_when_it_says_light() {
        assert!(colors_mode_is_light(&colors(&[("mode", "light")])));
        assert!(colors_mode_is_light(&colors(&[("mode", " Light ")])));
        assert!(!colors_mode_is_light(&colors(&[("mode", "dark")])));
        // No mode: dark, as the web app's `modeOf`, even on a white background.
        assert!(!colors_mode_is_light(&colors(&[("background", "#ffffff")])));
    }

    #[test]
    fn tokens_read_and_write_by_css_name() {
        let mut vars = ThemeVars::from_colors(theme("lantern").colors.as_ref().unwrap());
        for token in ThemeVars::TOKENS {
            assert!(vars.get(token).is_some(), "{token}");
        }
        assert_eq!(vars.get("--o-fg-light"), Some(0xe2d9cb));
        assert_eq!(vars.get("--o-orange"), Some(0xd69a6a));
        assert_eq!(vars.get("--brand"), None);

        assert!(vars.set("--o-accent", "#ff0000"));
        assert_eq!(vars.accent, 0xff0000);
        assert!(!vars.set("--o-accent", "red"));
        assert!(!vars.set("--accent", "#00ff00"));
        assert_eq!(vars.accent, 0xff0000);
    }

    #[test]
    fn split_palette_ids() {
        assert_eq!(split_palette_id("x"), Some(("x", ThemeHalf::Auto)));
        assert_eq!(split_palette_id("x@dark"), Some(("x", ThemeHalf::Dark)));
        assert_eq!(split_palette_id("x@light"), Some(("x", ThemeHalf::Light)));
        assert_eq!(split_palette_id("x@dim"), None);
    }

    #[test]
    fn b329b_x34_omarchy_colors_map_like_web() {
        // An Omarchy `colors.toml` with a light background, no `mode`, and keys that the web
        // mapping does not read (`color1`, `selection_background`).
        let omarchy = colors(&[
            ("background", "#fdf6e3"),
            ("foreground", "#586e75"),
            ("accent", "#268bd2"),
            ("color1", "#dc322f"),
            ("selection_background", "#eee8d5"),
        ]);
        let pal = Palette::from_desktop_theme("solarized-light", &omarchy);
        // `themeVars` (web/theme.js) by hand: missing tokens take the web fallbacks, and with no
        // `mode = "light"` the web draws it dark (`modeOf`).
        let web = [
            0xfdf6e3, 0xfdf6e3, 0xfdf6e3, 0xfdf6e3, 0x586e75, 0x586e75, 0x586e75, 0x268bd2,
            0xff9e64, 0x268bd2, 0xf7768e, 0xe0af68, 0x9ece6a, 0x7dcfff, 0x268bd2, 0xbb9af7,
        ];
        let got = [
            pal.bg, pal.bg_dark, pal.bg_darker, pal.bg_light, pal.fg, pal.fg_dim, pal.fg_bright,
            pal.accent, pal.brand, pal.selection, pal.red, pal.yellow, pal.green, pal.cyan,
            pal.blue, pal.magenta,
        ];
        assert_eq!(got, web);
        assert!(!pal.is_light, "no mode is dark, as on the web");
        assert_eq!(pal.id, "desktop");
        assert_eq!(pal.name, "solarized-light");

        // The same colors as a server theme give the same palette but for its id and name.
        let tokyo = Palette::from_desktop_theme("tokyo-night", &omarchy);
        assert_eq!(tokyo.name, "Tokyo Night", "a web palette id takes the palette's name");
        let mut light = omarchy.clone();
        light.insert("mode".into(), "light".into());
        assert!(Palette::from_desktop_theme("x", &light).is_light);
    }

    #[test]
    fn b329b_x35_stylesheet_tokens_parse_and_win() {
        let css = "/* --o-bg: #000000 */\n\
            @import url(x.css);\n\
            :root, html { --o-bg: #102030; --o-accent: #ABC !important; --o-red: rgb(1, 2, 3); --x: #fff }\n\
            @media (prefers-color-scheme: light) { :root { --o-bg: #ffffff; } }\n\
            .card { --o-fg: #eeeeee; }\n\
            :root { --o-accent: #d0a463 }";
        let tokens = parse_css_tokens(css);
        assert_eq!(
            tokens,
            vec![
                ("--o-bg".to_string(), "#102030".to_string()),
                ("--o-accent".to_string(), "#ABC".to_string()),
                ("--o-accent".to_string(), "#d0a463".to_string()),
            ]
        );

        let mut lantern = theme("lantern");
        lantern.css_tokens = tokens;
        let pal = lantern.palette(ThemeHalf::Auto, false).unwrap();
        assert_eq!(pal.bg, 0x102030);
        assert_eq!(pal.accent, 0xd0a463, "the later declaration wins");
        assert_eq!(pal.fg, 0xddd3c4, "other tokens stay as colors.toml has them");

        // A new list keeps the tokens of a theme whose files did not change, and drops them when
        // its `rev` changed.
        let wire: Vec<pp_protocol::types::ThemeInfo> = serde_json::from_value(
            serde_json::from_str::<serde_json::Value>(THEMES_JSON).unwrap()["themes"].clone(),
        )
        .unwrap();
        let kept = server_themes_from_wire(Some(vec![lantern.clone()]), &wire);
        assert_eq!(kept[0].css_tokens, lantern.css_tokens);
        let mut moved = lantern;
        moved.rev = Some("old".into());
        let dropped = server_themes_from_wire(Some(vec![moved]), &wire);
        assert!(dropped[0].css_tokens.is_empty());
    }

    #[test]
    fn b329b_wire_theme_with_missing_fields_converts() {
        let wire: pp_protocol::types::ThemeInfo =
            serde_json::from_str(r#"{"id": "bare"}"#).unwrap();
        let theme = ServerTheme::from_wire(&wire).expect("a theme with only an id converts");
        assert_eq!(theme.id, "bare");
        assert_eq!(theme.display_name(), "bare");
        assert!(!theme.usable, "no `usable` is not usable, as in the web app");
    }

    #[test]
    fn hello_wire_themes_convert() {
        let wire: Vec<pp_protocol::types::ThemeInfo> = serde_json::from_value(
            serde_json::from_str::<serde_json::Value>(THEMES_JSON).unwrap()["themes"].clone(),
        )
        .expect("the protocol type parses the list");
        let converted: Vec<ServerTheme> = wire.iter().filter_map(ServerTheme::from_wire).collect();
        assert_eq!(converted, list());
    }

    #[test]
    fn t24_sec13_non_ascii_hex_returns_none() {
        // Existing valid formats continue to parse.
        assert_eq!(parse_css_hex_color("#abc"), Some(0xaabbcc));
        assert_eq!(parse_css_hex_color("#abcd"), Some(0xaabbcc));
        assert_eq!(parse_css_hex_color("#123456"), Some(0x123456));
        assert_eq!(parse_css_hex_color("#12345680"), Some(0x123456));
        assert_eq!(parse_css_hex_color("rgb(18, 52, 86)"), Some(0x123456));
        assert_eq!(parse_css_hex_color("rgba(18, 52, 86, 0.5)"), Some(0x123456));

        for bad in [
            "#ä12345",
            "#12345é",
            "#é1",
            "#12345éa",
            "#aéééb",
            "#ééé\u{0}a",
            "#😀",
            "#😀12",
            "#1234😀",
            "#fffz",
            "#+12345",
            "rgb(1, 2, é)",
        ] {
            assert_eq!(
                parse_css_hex_color(bad),
                None,
                "expected None for non-ASCII or invalid color {bad:?}"
            );
        }
    }
}

#[cfg(test)]
mod web_palette_tests {
    use super::*;

    /// The web palettes, written out from pi-pocket `397d627e` (read only): `web/themes.js` for the
    /// first 24 and `web/themes/lantern/colors.toml` for Lantern. Each value is the CSS token that
    /// `themeVars` (`web/theme.js:619-648`) makes, in the slot order of [`ROLES`].
    /// Row: (desktop id, web name, light, values).
    #[allow(clippy::type_complexity)]
    const WEB: &[(&str, &str, bool, [u32; 16])] = &[
            // `pocket-neutral`: web/themes.js:9-26
            ("pocket-dark", "Pocket neutral", false, [0x14161b, 0x0f1116, 0x0a0b0f, 0x1e222a, 0xdce1ea, 0x8991a1, 0xf6f8fc, 0x7aa6e0, 0xff7a5c, 0x262d3a, 0xed7282, 0xe5b869, 0x78c896, 0x6dc4c0, 0x7aa6e0, 0xb896e8]),
            // `catppuccin`: web/themes.js:59-76
            ("catppuccin-mocha", "Catppuccin", false, [0x1e1e2e, 0x161622, 0x101019, 0x313244, 0xcdd6f4, 0x6c7086, 0xcdd6f4, 0x89b4fa, 0xf6b6ab, 0x45475a, 0xf38ba8, 0xf9e2af, 0xa6e3a1, 0x94e2d5, 0x89b4fa, 0xf5c2e7]),
            // `ethereal`: web/themes.js:109-126
            ("ethereal", "Ethereal", false, [0x060b1e, 0x040816, 0x030610, 0x131a3a, 0xffcead, 0x6d7db6, 0xffcead, 0x7d82d9, 0xeb8b54, 0x252e56, 0xed5b5a, 0xe9bb4f, 0x92a593, 0xa3bfd1, 0x7d82d9, 0xc89dc1]),
            // `everforest`: web/themes.js:134-151
            ("everforest", "Everforest", false, [0x2d353b, 0x21272c, 0x181d20, 0x343f44, 0xd3c6aa, 0x4f585e, 0xd3c6aa, 0x7fbbb3, 0xe09d7f, 0x3d484d, 0xe67e80, 0xdbbc7f, 0xa7c080, 0x83c092, 0x7fbbb3, 0xd699b6]),
            // `gruvbox`: web/themes.js:184-201
            ("gruvbox", "Gruvbox", false, [0x282828, 0x1e1e1e, 0x161616, 0x3c3836, 0xd4be98, 0x7c6f64, 0xd4be98, 0x7daea3, 0xe1875c, 0x504945, 0xea6962, 0xd8a657, 0xa9b665, 0x89b482, 0x7daea3, 0xd3869b]),
            // `hackerman`: web/themes.js:209-226
            ("hackerman", "Hackerman", false, [0x0b0c16, 0x080910, 0x06060c, 0x151828, 0xddf7ff, 0x6a6e95, 0xddf7ff, 0x82fb9c, 0x50f7a3, 0x1f253a, 0x50f872, 0x50f7d4, 0x4fe88f, 0x7cf8f7, 0x829dd4, 0x86a7df]),
            // `kanagawa`: web/themes.js:235-252
            ("kanagawa", "Kanagawa", false, [0x1f1f28, 0x17171e, 0x111116, 0x223249, 0xdcd7ba, 0x727169, 0xdcd7ba, 0xdcd7ba, 0xc17158, 0x363646, 0xc34043, 0xc0a36e, 0x76946a, 0x6a9589, 0x7e9cd8, 0x957fb8]),
            // `last-horizon`: web/themes.js:260-277
            ("last-horizon", "Last Horizon", false, [0x0c0b0c, 0x090809, 0x060606, 0x0c0b0c, 0xfafcfb, 0x584e51, 0xe2dddc, 0xb59790, 0x6b5e73, 0x584e51, 0xc38b7b, 0x6b5e73, 0x87a9b0, 0xa5a0b6, 0xb59790, 0xc4d8e2]),
            // `lumon`: web/themes.js:286-303
            ("lumon", "Lumon", false, [0x16242d, 0x101b21, 0x0b1216, 0x1b2d40, 0xd6e2ee, 0x4d86b0, 0xf2fcff, 0x8bc9eb, 0x8bc9eb, 0x243d56, 0x4d86b0, 0x6fa4c9, 0x5e95bc, 0xb4e4f6, 0x6fb8e3, 0x8bc9eb]),
            // `matte-black`: web/themes.js:336-353
            ("matte-black", "Matte Black", false, [0x121212, 0x0d0d0d, 0x090909, 0x1e1e1e, 0xbebebe, 0x555555, 0xbebebe, 0xe68e0d, 0xc63d3d, 0x2a2a2a, 0xd35f5f, 0xb91c1c, 0xffc107, 0xbebebe, 0xe68e0d, 0xd35f5f]),
            // `miasma`: web/themes.js:361-378
            ("miasma", "Miasma", false, [0x222222, 0x191919, 0x121212, 0x2c2c2c, 0xc2c2b0, 0x555555, 0xc2c2b0, 0x78824b, 0x8d6242, 0x383838, 0x685742, 0xb36d43, 0x5f875f, 0xc9a554, 0x78824b, 0xbb7744]),
            // `nord`: web/themes.js:386-403
            ("nord", "Nord", false, [0x2e3440, 0x222730, 0x191c23, 0x3b4252, 0xd8dee9, 0x667080, 0xd8dee9, 0x81a1c1, 0xd5967a, 0x434c5e, 0xbf616a, 0xebcb8b, 0xa3be8c, 0x88c0d0, 0x81a1c1, 0xb48ead]),
            // `osaka-jade`: web/themes.js:411-428
            ("osaka-jade", "Osaka Jade", false, [0x111c18, 0x0c1512, 0x090f0d, 0x23372b, 0xc1c497, 0x81b8a8, 0xf7e8b2, 0x509475, 0xa2734b, 0x32473b, 0xff5345, 0x459451, 0x549e6a, 0x2dd5b7, 0x509475, 0xd2689c]),
            // `retro-82`: web/themes.js:436-453
            ("retro-82", "Retro 82", false, [0x05182e, 0x031222, 0x020c17, 0x0a2540, 0xf6dcac, 0x3f8f8a, 0xf6dcac, 0xfaa968, 0xfaa968, 0x134e5a, 0xf85525, 0xe97b3c, 0x028391, 0x8cbfb8, 0x3f8f8a, 0x3f8f8a]),
            // `ristretto`: web/themes.js:461-478
            ("ristretto", "Ristretto", false, [0x2c2525, 0x211b1b, 0x181414, 0x3d2f2a, 0xe6d9db, 0x72696a, 0xe6d9db, 0xf38d70, 0xfb9a77, 0x403e41, 0xfd6883, 0xf9cc6c, 0xadda78, 0x85dacc, 0xf38d70, 0xa8a9eb]),
            // `solitude`: web/themes.js:511-528
            ("solitude", "Solitude", false, [0x101315, 0x0c0e10, 0x080a0b, 0x101315, 0xcacccc, 0x4b4e55, 0xa5aeb4, 0x798186, 0xc9c2b4, 0x343d41, 0x565d60, 0xd9dbdc, 0x9fa5a9, 0x707070, 0x798186, 0xaeaeae]),
            // `tokyo-night`: web/themes.js:537-554
            ("tokyo-night", "Tokyo Night", false, [0x1a1b26, 0x13141c, 0x0e0e14, 0x24283b, 0xa9b1d6, 0x565f89, 0xc0caf5, 0x7aa2f7, 0xeb927b, 0x292e42, 0xf7768e, 0xe0af68, 0x9ece6a, 0x449dab, 0x7aa2f7, 0xad8ee6]),
            // `vantablack`: web/themes.js:562-579
            ("vantablack", "Vantablack", false, [0x000000, 0x090909, 0x070707, 0x1a1a1a, 0xffffff, 0x505050, 0xffffff, 0x8d8d8d, 0xb9b9b9, 0x1a1a1a, 0xa4a4a4, 0xcecece, 0xb6b6b6, 0xb0b0b0, 0x8d8d8d, 0x9b9b9b]),
            // `pocket-neutral-light`: web/themes.js:34-51
            ("pocket-light", "Pocket neutral light", true, [0xf5f7fa, 0xeceff4, 0xe4e8ef, 0xffffff, 0x1b2029, 0x5b6373, 0x10141c, 0x386ab0, 0xcc5036, 0xdce4f2, 0xc84656, 0x9b6b18, 0x357c51, 0x2b787a, 0x386ab0, 0x7b54a8]),
            // `catppuccin-latte`: web/themes.js:84-101
            ("catppuccin-latte", "Catppuccin Latte", true, [0xeff1f5, 0xe3e4e8, 0xd7d8dc, 0xdce0e8, 0x4c4f69, 0x9ca0b0, 0x4c4f69, 0x1e66f5, 0xd84e2b, 0xccd0da, 0xd20f39, 0xdf8e1d, 0x40a02b, 0x179299, 0x1e66f5, 0xea76cb]),
            // `flexoki-light`: web/themes.js:159-176
            ("flexoki-light", "Flexoki Light", true, [0xfffcf0, 0xf2efe4, 0xe5e2d8, 0xe6e4d9, 0x100f0f, 0x878580, 0x100f0f, 0x205ea6, 0xd0772b, 0xcecdc3, 0xd14d41, 0xd0a215, 0x879a39, 0x3aa99f, 0x205ea6, 0xce5d97]),
            // `lupine`: web/themes.js:311-328
            ("lupine", "Lupine", true, [0xfafafa, 0xececec, 0xdedede, 0xf5f5f5, 0x212121, 0x757575, 0x000000, 0x3264eb, 0x026fde, 0xd0d0d0, 0xc900c4, 0x026fde, 0x4a2fd0, 0x0c67de, 0x3264eb, 0x8a4ad7]),
            // `rose-pine`: web/themes.js:486-503
            ("rose-pine-light", "Rosé Pine", true, [0xfaf4ed, 0xede7e1, 0xe1dbd5, 0xf2e9e1, 0x575279, 0x9893a5, 0x575279, 0x56949f, 0xcf8057, 0xdfdad9, 0xb4637a, 0xea9d34, 0x286983, 0xd7827e, 0x56949f, 0x907aa9]),
            // `white`: web/themes.js:587-604
            ("white", "White", true, [0xffffff, 0xf5f5f5, 0xe8e8e8, 0xc0c0c0, 0x000000, 0xc0c0c0, 0x000000, 0x6e6e6e, 0x4a4a4a, 0xc0c0c0, 0x2a2a2a, 0x4a4a4a, 0x3a3a3a, 0x3e3e3e, 0x1a1a1a, 0x2e2e2e]),
            // `lantern`: web/themes/lantern/colors.toml:6-25
            ("lantern", "Lantern", false, [0x211e1b, 0x1b1816, 0x171412, 0x2a2622, 0xddd3c4, 0x8a8073, 0xebe3d6, 0xd0a463, 0xd69a6a, 0x3a3125, 0xd98a7c, 0xd8b46a, 0xa3b58c, 0x8fb5ad, 0x8fa8c8, 0xc49ab5]),
    ];

    const ROLES: [&str; 16] = [
        "bg", "bg_dark", "bg_darker", "bg_light", "fg", "fg_dim", "fg_bright", "accent", "brand",
        "selection", "red", "yellow", "green", "cyan", "blue", "magenta",
    ];

    fn slots(p: &PaletteDef) -> [u32; 16] {
        [
            p.bg, p.bg_dark, p.bg_darker, p.bg_light, p.fg, p.fg_dim, p.fg_bright, p.accent,
            p.brand, p.selection, p.red, p.yellow, p.green, p.cyan, p.blue, p.magenta,
        ]
    }

    #[test]
    fn every_builtin_palette_equals_the_web_palette_value_by_value() {
        assert_eq!(PALETTES.len(), WEB.len(), "one built-in palette for each web palette");
        for (pal, (id, name, light, web)) in PALETTES.iter().zip(WEB) {
            assert_eq!(pal.id, *id, "the web order (dark, then light, then Lantern)");
            assert_eq!(pal.name, *name, "{id}: name");
            assert_eq!(pal.is_light, *light, "{id}: mode");
            for (role, (got, want)) in ROLES.iter().zip(slots(pal).iter().zip(web)) {
                assert_eq!(got, want, "{id}.{role}: desktop {got:06x}, web {want:06x}");
            }
            // Choosing colors keeps the look (web `chooseTheme`, `theme.js:841-852`): only Lantern
            // names its own look.
            let look = if *id == "lantern" { ThemeLook::Lantern } else { ThemeLook::Pocket };
            assert_eq!(pal.look_hint, look, "{id}: look_hint");
        }
    }

    #[test]
    fn gruvbox_is_the_web_gruvbox_with_the_aqua_accent() {
        let (_, gruvbox) = palette_by_id("gruvbox").unwrap();
        assert_eq!(gruvbox.accent, 0x7daea3, "web/themes.js:184");
        assert_eq!(gruvbox.brand, 0xe1875c, "--o-orange, web/themes.js:197");
        assert_eq!(gruvbox.accent_hue(), AccentHue::Palette);
        assert_eq!(gruvbox.look_hint, ThemeLook::Pocket);
    }

    #[test]
    fn web_palette_ids_find_the_desktop_palette() {
        for (web, desktop) in WEB_PALETTE_IDS {
            let (idx, pal) = palette_by_id(web).unwrap_or_else(|| panic!("{web}"));
            assert_eq!(pal.id, desktop);
            assert_eq!(palette_by_id(desktop).map(|(i, _)| i), Some(idx));
        }
        for (id, ..) in WEB {
            assert!(palette_by_id(id).is_some(), "{id}");
        }
        assert!(palette_by_id("no-such-palette").is_none());
    }

    #[test]
    fn builtin_palettes_match_the_server_theme_mapping() {
        // A built-in palette is the web palette after `themeVars`: the same mapping as a server
        // palette (`Palette::from_theme_vars`), so the two paths agree token by token.
        let mut lantern = HashMap::new();
        for (key, value) in [
            ("mode", "dark"),
            ("accent", "#d0a463"),
            ("selection", "#3a3125"),
            ("background", "#211e1b"),
            ("dark_background", "#1b1816"),
            ("darker_background", "#171412"),
            ("lighter_background", "#2a2622"),
            ("foreground", "#ddd3c4"),
            ("dark_foreground", "#8a8073"),
            ("light_foreground", "#e2d9cb"),
            ("bright_foreground", "#ebe3d6"),
            ("red", "#d98a7c"),
            ("yellow", "#d8b46a"),
            ("orange", "#d69a6a"),
            ("green", "#a3b58c"),
            ("cyan", "#8fb5ad"),
            ("blue", "#8fa8c8"),
            ("magenta", "#c49ab5"),
        ] {
            lantern.insert(key.to_string(), value.to_string());
        }
        let builtin = Palette::from(palette_by_id("lantern").unwrap().1);
        let mapped = Palette::from_theme_vars(
            "lantern",
            "Lantern",
            &ThemeVars::from_colors(&lantern),
            colors_mode_is_light(&lantern),
            ThemeLook::Lantern,
        );
        assert_eq!(mapped, builtin);
    }
}
