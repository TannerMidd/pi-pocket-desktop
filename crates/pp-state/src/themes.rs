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

/// Parses `#rgb`, `#rrggbb`, `#rrggbbaa`, or `rgb(r, g, b)` into a packed `0xRRGGBB` value.
pub fn parse_css_hex_color(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        match hex.len() {
            3 | 4 => {
                let bytes = hex.as_bytes();
                let r = u32::from_str_radix(std::str::from_utf8(&bytes[0..1]).ok()?, 16).ok()?;
                let g = u32::from_str_radix(std::str::from_utf8(&bytes[1..2]).ok()?, 16).ok()?;
                let b = u32::from_str_radix(std::str::from_utf8(&bytes[2..3]).ok()?, 16).ok()?;
                Some(((r * 17) << 16) | ((g * 17) << 8) | (b * 17))
            }
            6 => u32::from_str_radix(hex, 16).ok(),
            8 => u32::from_str_radix(&hex[..6], 16).ok(),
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

fn is_light_color(rgb: u32) -> bool {
    let r = ((rgb >> 16) & 0xff) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xff) as f32 / 255.0;
    let b = (rgb & 0xff) as f32 / 255.0;
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    luma > 0.5
}

fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let ar = ((a >> 16) & 0xff) as f32;
    let ag = ((a >> 8) & 0xff) as f32;
    let ab = (a & 0xff) as f32;
    let br = ((b >> 16) & 0xff) as f32;
    let bg = ((b >> 8) & 0xff) as f32;
    let bb = (b & 0xff) as f32;
    let r = (ar * inv + br * t).round().clamp(0.0, 255.0) as u32;
    let g = (ag * inv + bg * t).round().clamp(0.0, 255.0) as u32;
    let bl = (ab * inv + bb * t).round().clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | bl
}

impl Palette {
    /// Builds a [`Palette`] from an Omarchy `colors.toml` color map returned by `GET /api/theme`.
    pub fn from_desktop_theme(name: &str, colors: &HashMap<String, String>) -> Palette {
        let pick = |keys: &[&str]| -> Option<u32> {
            keys.iter()
                .filter_map(|k| colors.get(*k))
                .find_map(|raw| parse_css_hex_color(raw))
        };

        let bg = pick(&["background"]).unwrap_or(0x1a1b26);
        let is_light = match colors.get("mode").map(|s| s.trim().to_ascii_lowercase()) {
            Some(ref m) if m == "light" => true,
            Some(ref m) if m == "dark" => false,
            _ => is_light_color(bg),
        };
        let fg = pick(&["foreground"]).unwrap_or(if is_light { 0x1b2029 } else { 0xc0caf5 });

        let bg_dark = pick(&["dark_background"]).unwrap_or_else(|| {
            if is_light {
                mix_rgb(bg, fg, 0.05)
            } else {
                mix_rgb(bg, 0x000000, 0.18)
            }
        });
        let bg_darker = pick(&["darker_background", "dark_background"]).unwrap_or_else(|| {
            if is_light {
                mix_rgb(bg, fg, 0.095)
            } else {
                mix_rgb(bg, 0x000000, 0.34)
            }
        });
        let bg_light = pick(&["lighter_background"]).unwrap_or_else(|| {
            if is_light {
                mix_rgb(bg, 0xffffff, 0.72)
            } else {
                mix_rgb(bg, 0xffffff, 0.08)
            }
        });

        let fg_dim = pick(&["dark_foreground", "muted", "color8", "light_foreground"])
            .unwrap_or_else(|| mix_rgb(fg, bg, 0.38));
        let fg_bright = pick(&["bright_foreground", "light_foreground"]).unwrap_or_else(|| {
            if is_light {
                mix_rgb(fg, 0x000000, 0.25)
            } else {
                mix_rgb(fg, 0xffffff, 0.25)
            }
        });

        let accent = pick(&["accent", "blue", "color4"]).unwrap_or(fg);
        let brand = pick(&["orange", "accent", "yellow", "color3"]).unwrap_or(accent);
        let selection = pick(&["selection", "selection_background", "lighter_background"])
            .unwrap_or_else(|| mix_rgb(bg, accent, if is_light { 0.18 } else { 0.24 }));

        let red = pick(&["red", "color1"]).unwrap_or(if is_light { 0xc03244 } else { 0xf7768e });
        let yellow = pick(&["yellow", "bright_yellow", "color3"])
            .unwrap_or(if is_light { 0x966310 } else { 0xe0af68 });
        let green =
            pick(&["green", "color2"]).unwrap_or(if is_light { 0x1f7646 } else { 0x9ece6a });
        let cyan = pick(&["cyan", "color6"]).unwrap_or(if is_light { 0x187373 } else { 0x7dcfff });
        let blue = pick(&["blue", "color4", "accent"]).unwrap_or(accent);
        let magenta =
            pick(&["magenta", "color5"]).unwrap_or(if is_light { 0x7244b8 } else { 0xbb9af7 });

        let display_name = if name.trim().is_empty() {
            "Desktop".to_string()
        } else {
            name.trim().to_string()
        };

        Palette {
            id: "desktop".to_string(),
            name: display_name,
            is_light,
            look_hint: ThemeLook::Pocket,
            bg,
            bg_dark,
            bg_darker,
            bg_light,
            fg,
            fg_dim,
            fg_bright,
            accent,
            brand,
            selection,
            red,
            yellow,
            green,
            cyan,
            blue,
            magenta,
        }
    }
}

/// 14 authentic Pi Pocket palettes.
pub const PALETTES: &[PaletteDef] = &[
    PaletteDef {
        id: "pocket-dark",
        name: "Pocket Neutral",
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
    PaletteDef {
        id: "pocket-light",
        name: "Pocket Neutral Light",
        is_light: true,
        look_hint: ThemeLook::Pocket,
        bg: 0xf5f7fa,
        bg_dark: 0xeceff4,
        bg_darker: 0xe3e7ef,
        bg_light: 0xffffff,
        fg: 0x1b2029,
        fg_dim: 0x555e70,
        fg_bright: 0x10141c,
        accent: 0x2e5fa3,
        brand: 0xc44329,
        selection: 0xd9e4f5,
        red: 0xc03244,
        yellow: 0x966310,
        green: 0x1f7646,
        cyan: 0x187373,
        blue: 0x2e5fa3,
        magenta: 0x7244b8,
    },
    PaletteDef {
        id: "lantern",
        name: "Lantern",
        is_light: false,
        look_hint: ThemeLook::Lantern,
        bg: 0x211e1b,
        bg_dark: 0x1b1815,
        bg_darker: 0x141210,
        bg_light: 0x2c2824,
        fg: 0xddd3c4,
        fg_dim: 0x968a7b,
        fg_bright: 0xefe7da,
        accent: 0xd0a463,
        brand: 0xd0a463,
        selection: 0x3b3329,
        red: 0xd46a6a,
        yellow: 0xd0a463,
        green: 0x84a97c,
        cyan: 0x73a9a4,
        blue: 0x7e9cc4,
        magenta: 0xb28ab8,
    },
    PaletteDef {
        id: "tokyo-night",
        name: "Tokyo Night",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x1a1b26,
        bg_dark: 0x16161e,
        bg_darker: 0x101017,
        bg_light: 0x24283b,
        fg: 0xc0caf5,
        fg_dim: 0x787c99,
        fg_bright: 0xe0e8ff,
        accent: 0x7aa2f7,
        brand: 0xff9e64,
        selection: 0x2e3c64,
        red: 0xf7768e,
        yellow: 0xe0af68,
        green: 0x9ece6a,
        cyan: 0x7dcfff,
        blue: 0x7aa2f7,
        magenta: 0xbb9af7,
    },
    PaletteDef {
        id: "catppuccin-mocha",
        name: "Catppuccin Mocha",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x1e1e2e,
        bg_dark: 0x181825,
        bg_darker: 0x11111b,
        bg_light: 0x313244,
        fg: 0xcdd6f4,
        fg_dim: 0x9399b2,
        fg_bright: 0xeef1fc,
        accent: 0x89b4fa,
        brand: 0xfab387,
        selection: 0x3b3d54,
        red: 0xf38ba8,
        yellow: 0xf9e2af,
        green: 0xa6e3a1,
        cyan: 0x94e2d5,
        blue: 0x89b4fa,
        magenta: 0xcba6f7,
    },
    PaletteDef {
        id: "catppuccin-latte",
        name: "Catppuccin Latte",
        is_light: true,
        look_hint: ThemeLook::Pocket,
        bg: 0xeff1f5,
        bg_dark: 0xe6e9ef,
        bg_darker: 0xdce0e8,
        bg_light: 0xffffff,
        fg: 0x4c4f69,
        fg_dim: 0x6c6f85,
        fg_bright: 0x282a3b,
        accent: 0x1e66f5,
        brand: 0xfe640b,
        selection: 0xd2dcf5,
        red: 0xd20f39,
        yellow: 0xdf8e1d,
        green: 0x40a02b,
        cyan: 0x179299,
        blue: 0x1e66f5,
        magenta: 0x8839ef,
    },
    PaletteDef {
        id: "nord",
        name: "Nord",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x2e3440,
        bg_dark: 0x272c36,
        bg_darker: 0x20242d,
        bg_light: 0x3b4252,
        fg: 0xd8dee9,
        fg_dim: 0x9aa5b8,
        fg_bright: 0xeceff4,
        accent: 0x88c0d0,
        brand: 0xd08770,
        selection: 0x434c5e,
        red: 0xbf616a,
        yellow: 0xebcb8b,
        green: 0xa3be8c,
        cyan: 0x88c0d0,
        blue: 0x81a1c1,
        magenta: 0xb48ead,
    },
    PaletteDef {
        id: "gruvbox",
        name: "Gruvbox",
        is_light: false,
        look_hint: ThemeLook::Lantern,
        bg: 0x282828,
        bg_dark: 0x1d2021,
        bg_darker: 0x161819,
        bg_light: 0x3c3836,
        fg: 0xebdbb2,
        fg_dim: 0xa89984,
        fg_bright: 0xfbf1c7,
        accent: 0xd79921,
        brand: 0xfe8019,
        selection: 0x504945,
        red: 0xfb4934,
        yellow: 0xfabd2f,
        green: 0xb8bb26,
        cyan: 0x8ec07c,
        blue: 0x83a598,
        magenta: 0xd3869b,
    },
    PaletteDef {
        id: "kanagawa",
        name: "Kanagawa",
        is_light: false,
        look_hint: ThemeLook::Lantern,
        bg: 0x1f1f28,
        bg_dark: 0x181820,
        bg_darker: 0x121218,
        bg_light: 0x2a2a37,
        fg: 0xdcd7ba,
        fg_dim: 0x938aa9,
        fg_bright: 0xf2ecdc,
        accent: 0x7e9cd8,
        brand: 0xffa066,
        selection: 0x2d4f67,
        red: 0xe82424,
        yellow: 0xe6c384,
        green: 0x98bb6c,
        cyan: 0x7aa89f,
        blue: 0x7e9cd8,
        magenta: 0x957fb8,
    },
    PaletteDef {
        id: "everforest",
        name: "Everforest",
        is_light: false,
        look_hint: ThemeLook::Lantern,
        bg: 0x2d353b,
        bg_dark: 0x272e33,
        bg_darker: 0x1e2326,
        bg_light: 0x38424a,
        fg: 0xd3c6aa,
        fg_dim: 0x9da9a0,
        fg_bright: 0xe9e1ce,
        accent: 0xa7c080,
        brand: 0xe69875,
        selection: 0x425047,
        red: 0xe67e80,
        yellow: 0xdbbc7f,
        green: 0xa7c080,
        cyan: 0x83c092,
        blue: 0x7fbbb3,
        magenta: 0xd699b6,
    },
    PaletteDef {
        id: "rose-pine-light",
        name: "Rosé Pine Dawn",
        is_light: true,
        look_hint: ThemeLook::Lantern,
        bg: 0xfaf4ed,
        bg_dark: 0xf2e9e1,
        bg_darker: 0xe8ddd3,
        bg_light: 0xfffaf3,
        fg: 0x575279,
        fg_dim: 0x797593,
        fg_bright: 0x35314f,
        accent: 0x286983,
        brand: 0xd7827e,
        selection: 0xdfdad9,
        red: 0xb4637a,
        yellow: 0xea9d34,
        green: 0x56949f,
        cyan: 0x286983,
        blue: 0x3d7a99,
        magenta: 0x907aa9,
    },
    PaletteDef {
        id: "matte-black",
        name: "Matte Black",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x121212,
        bg_dark: 0x0c0c0c,
        bg_darker: 0x060606,
        bg_light: 0x1e1e1e,
        fg: 0xdadada,
        fg_dim: 0x8a8a8a,
        fg_bright: 0xf5f5f5,
        accent: 0xe68e0d,
        brand: 0xff7a5c,
        selection: 0x2a2a2a,
        red: 0xd35f5f,
        yellow: 0xe6b450,
        green: 0x7dc27d,
        cyan: 0x6ec2c2,
        blue: 0x6ea0e6,
        magenta: 0xb88be6,
    },
    PaletteDef {
        id: "osaka-jade",
        name: "Osaka Jade",
        is_light: false,
        look_hint: ThemeLook::Pocket,
        bg: 0x111c18,
        bg_dark: 0x0c1512,
        bg_darker: 0x080e0c,
        bg_light: 0x1a2b25,
        fg: 0xc1d6cc,
        fg_dim: 0x7a998c,
        fg_bright: 0xe5f4ec,
        accent: 0x549e6a,
        brand: 0x75d093,
        selection: 0x223b32,
        red: 0xe06c75,
        yellow: 0xe5c07b,
        green: 0x75d093,
        cyan: 0x56b6c2,
        blue: 0x61afef,
        magenta: 0xc678dd,
    },
    PaletteDef {
        id: "lumon",
        name: "Lumon",
        is_light: true,
        look_hint: ThemeLook::Pocket,
        bg: 0xf1f5f6,
        bg_dark: 0xe6eef0,
        bg_darker: 0xdbe5e8,
        bg_light: 0xffffff,
        fg: 0x1b2d36,
        fg_dim: 0x5a737f,
        fg_bright: 0x0d1b22,
        accent: 0x25748a,
        brand: 0x1d6c7d,
        selection: 0xcde4eb,
        red: 0xc4454d,
        yellow: 0xb88423,
        green: 0x288462,
        cyan: 0x1d7c8c,
        blue: 0x2b6cb0,
        magenta: 0x6b5b95,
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

/// Finds a palette index and definition by its stable string identifier.
pub fn palette_by_id(id: &str) -> Option<(usize, &'static PaletteDef)> {
    let needle = id.trim();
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
