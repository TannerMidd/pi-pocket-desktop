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
    /// The hue of the theme accent, as the web Pocket look picks it ([`AccentHue`]).
    pub fn accent_hue(&self) -> AccentHue {
        AccentHue::of_palette(&self.id, self.is_light)
    }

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
}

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
        serde_json::to_value(wire)
            .ok()
            .and_then(|value| serde_json::from_value(value).ok())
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
        Some(Palette::from_theme_vars(
            id,
            name,
            &ThemeVars::from_colors(colors),
            colors_mode_is_light(colors),
            self.look_hint(),
        ))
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
    fn hello_wire_themes_convert() {
        let wire: Vec<pp_protocol::types::ThemeInfo> = serde_json::from_value(
            serde_json::from_str::<serde_json::Value>(THEMES_JSON).unwrap()["themes"].clone(),
        )
        .expect("the protocol type parses the list");
        let converted: Vec<ServerTheme> = wire.iter().filter_map(ServerTheme::from_wire).collect();
        assert_eq!(converted, list());
    }
}
