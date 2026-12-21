//! Built-in and custom sRGB palette specifications matching `web/themes.js` and `web/themes/lantern/colors.toml`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::color::parse_css_hex_color;

/// Visual chrome look for Pi Pocket Desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeLook {
    /// Graphite planes, 12-16pt curves, warm coral CTA on Pocket neutral (`web/themes/pocket/theme.css`).
    #[default]
    Pocket,
    /// Warm brown-grey editorial reading look, quiet hairlines, no shadows at rest (`web/themes/lantern/frame.css`).
    Lantern,
}

impl ThemeLook {
    pub const ALL: &'static [ThemeLook] = &[ThemeLook::Pocket, ThemeLook::Lantern];

    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Pocket => "pocket",
            Self::Lantern => "lantern",
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pocket => "Pocket",
            Self::Lantern => "Lantern",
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

/// Requested color scheme mode (`Light`, `Dark`, or `Auto` following the OS setting).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    #[default]
    Auto,
    Dark,
    Light,
}

impl ThemeMode {
    /// Resolves whether the effective scheme is light given the OS `system_is_light` flag.
    #[inline]
    pub const fn is_light(self, system_is_light: bool) -> bool {
        match self {
            Self::Auto => system_is_light,
            Self::Dark => false,
            Self::Light => true,
        }
    }
}

/// The hue source of `--hue` / `--accent` in the Pocket look (`web/themes/pocket/theme.css`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccentHue {
    /// Palette's own `--o-accent`.
    #[default]
    Palette,
    /// Pocket neutral dark warm coral (`#ff7a5c`) + crimson-shifted error (`h - 14deg`).
    PocketNeutral,
    /// Pocket neutral light warm coral (`#e05638`) + crimson-shifted error (`h - 14deg`).
    PocketNeutralLight,
}

impl AccentHue {
    pub const POCKET_NEUTRAL: u32 = 0xff7a5c;
    pub const POCKET_NEUTRAL_LIGHT: u32 = 0xe05638;

    pub fn of_palette(id: &str, is_light: bool) -> Self {
        if is_light && matches!(id, "pocket-light" | "pocket-neutral-light") {
            Self::PocketNeutralLight
        } else if matches!(id, "pocket-dark" | "pocket-light") || id.starts_with("pocket-neutral") {
            Self::PocketNeutral
        } else {
            Self::Palette
        }
    }

    #[inline]
    pub const fn rgb(self, palette_accent: u32) -> u32 {
        match self {
            Self::Palette => palette_accent,
            Self::PocketNeutral => Self::POCKET_NEUTRAL,
            Self::PocketNeutralLight => Self::POCKET_NEUTRAL_LIGHT,
        }
    }
}

/// Self-contained 24-bit sRGB (`0xRRGGBB`) palette specification mirroring CSS `--o-*` tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaletteSpec {
    pub bg: u32,
    pub bg_dark: u32,
    pub bg_darker: u32,
    pub bg_light: u32,
    pub fg: u32,
    pub fg_dim: u32,
    pub fg_light: u32,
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
    pub is_light: bool,
    pub accent_hue: AccentHue,
}

impl Default for PaletteSpec {
    fn default() -> Self {
        Self::pocket_neutral()
    }
}

impl PaletteSpec {
    /// Pi Pocket default dark palette (`web/themes.js` `pocket-neutral`).
    pub const fn pocket_neutral() -> Self {
        Self {
            bg: 0x14161b,
            bg_dark: 0x0f1116,
            bg_darker: 0x0a0b0f,
            bg_light: 0x1e222a,
            fg: 0xdce1ea,
            fg_dim: 0x8991a1,
            fg_light: 0xe8ecf4,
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
            is_light: false,
            accent_hue: AccentHue::PocketNeutral,
        }
    }

    /// Pi Pocket default light palette (`web/themes.js` `pocket-neutral-light`).
    pub const fn pocket_neutral_light() -> Self {
        Self {
            bg: 0xf5f7fa,
            bg_dark: 0xeceff4,
            bg_darker: 0xe4e8ef,
            bg_light: 0xffffff,
            fg: 0x1b2029,
            fg_dim: 0x5b6373,
            fg_light: 0x1b2029,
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
            is_light: true,
            accent_hue: AccentHue::PocketNeutralLight,
        }
    }

    /// Fallback dark palette (`web/style.css:169-185` Tokyo Night).
    pub const fn tokyo_night() -> Self {
        Self {
            bg: 0x1a1b26,
            bg_dark: 0x13141c,
            bg_darker: 0x0e0e14,
            bg_light: 0x24283b,
            fg: 0xa9b1d6,
            fg_dim: 0x565f89,
            fg_light: 0xb4bee6,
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
            is_light: false,
            accent_hue: AccentHue::Palette,
        }
    }

    /// Lantern dusk palette (`web/themes/lantern/colors.toml`).
    pub const fn lantern() -> Self {
        Self {
            bg: 0x211e1b,
            bg_dark: 0x1b1816,
            bg_darker: 0x171412,
            bg_light: 0x2a2622,
            fg: 0xddd3c4,
            fg_dim: 0x8a8073,
            fg_light: 0xe2d9cb,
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
            is_light: false,
            accent_hue: AccentHue::Palette,
        }
    }

    /// Catppuccin Mocha (`web/themes.js` `catppuccin`).
    pub const fn catppuccin() -> Self {
        Self {
            bg: 0x1e1e2e,
            bg_dark: 0x161622,
            bg_darker: 0x101019,
            bg_light: 0x313244,
            fg: 0xcdd6f4,
            fg_dim: 0x6c7086,
            fg_light: 0xbac2de,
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
            is_light: false,
            accent_hue: AccentHue::Palette,
        }
    }

    /// Catppuccin Latte (`web/themes.js` `catppuccin-latte`).
    pub const fn catppuccin_latte() -> Self {
        Self {
            bg: 0xeff1f5,
            bg_dark: 0xe3e4e8,
            bg_darker: 0xd7d8dc,
            bg_light: 0xdce0e8,
            fg: 0x4c4f69,
            fg_dim: 0x9ca0b0,
            fg_light: 0x5c5f77,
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
            is_light: true,
            accent_hue: AccentHue::Palette,
        }
    }

    /// Gruvbox (`web/themes.js` `gruvbox`).
    pub const fn gruvbox() -> Self {
        Self {
            bg: 0x282828,
            bg_dark: 0x1e1e1e,
            bg_darker: 0x161616,
            bg_light: 0x3c3836,
            fg: 0xd4be98,
            fg_dim: 0x7c6f64,
            fg_light: 0xbdae93,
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
            is_light: false,
            accent_hue: AccentHue::Palette,
        }
    }

    /// Nord (`web/themes.js` `nord`).
    pub const fn nord() -> Self {
        Self {
            bg: 0x2e3440,
            bg_dark: 0x222730,
            bg_darker: 0x191c23,
            bg_light: 0x3b4252,
            fg: 0xd8dee9,
            fg_dim: 0x667080,
            fg_light: 0xadb5c4,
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
            is_light: false,
            accent_hue: AccentHue::Palette,
        }
    }

    /// Flexoki Light (`web/themes.js` `flexoki-light`).
    pub const fn flexoki_light() -> Self {
        Self {
            bg: 0xfffcf0,
            bg_dark: 0xf2efe4,
            bg_darker: 0xe5e2d8,
            bg_light: 0xe6e4d9,
            fg: 0x100f0f,
            fg_dim: 0x878580,
            fg_light: 0x403e3c,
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
            is_light: true,
            accent_hue: AccentHue::Palette,
        }
    }

    /// Rosé Pine (`web/themes.js` `rose-pine`, light mode).
    pub const fn rose_pine() -> Self {
        Self {
            bg: 0xfaf4ed,
            bg_dark: 0xede7e1,
            bg_darker: 0xe1dbd5,
            bg_light: 0xf2e9e1,
            fg: 0x575279,
            fg_dim: 0x9893a5,
            fg_light: 0x6e6a86,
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
            is_light: true,
            accent_hue: AccentHue::Palette,
        }
    }

    /// Vantablack (`web/themes.js` `vantablack`, extreme pure-black dark palette).
    pub const fn vantablack() -> Self {
        Self {
            bg: 0x000000,
            bg_dark: 0x090909,
            bg_darker: 0x070707,
            bg_light: 0x1a1a1a,
            fg: 0xffffff,
            fg_dim: 0x505050,
            fg_light: 0xececec,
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
            is_light: false,
            accent_hue: AccentHue::Palette,
        }
    }

    /// White (`web/themes.js` `white`, extreme pure-white light palette).
    pub const fn white() -> Self {
        Self {
            bg: 0xffffff,
            bg_dark: 0xf5f5f5,
            bg_darker: 0xe8e8e8,
            bg_light: 0xc0c0c0,
            fg: 0x000000,
            fg_dim: 0xc0c0c0,
            fg_light: 0x000000,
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
            is_light: true,
            accent_hue: AccentHue::Palette,
        }
    }

    /// Resolves a built-in palette by web or desktop ID, respecting `mode` + `system_is_light`
    /// when a paired base ID (e.g. `"pocket"`, `"pocket-neutral"`, `"catppuccin"`) is passed.
    pub fn by_id(id: &str, mode: ThemeMode, system_is_light: bool) -> Option<Self> {
        let light = mode.is_light(system_is_light);
        match id.trim().to_ascii_lowercase().as_str() {
            "pocket" | "pocket-neutral" if light && mode != ThemeMode::Dark => {
                Some(Self::pocket_neutral_light())
            }
            "pocket-dark" | "pocket-neutral" | "pocket" => Some(Self::pocket_neutral()),
            "pocket-light" | "pocket-neutral-light" => Some(Self::pocket_neutral_light()),
            "tokyo-night" => Some(Self::tokyo_night()),
            "lantern" => Some(Self::lantern()),
            "catppuccin" if light && mode == ThemeMode::Auto => Some(Self::catppuccin_latte()),
            "catppuccin" => Some(Self::catppuccin()),
            "catppuccin-latte" => Some(Self::catppuccin_latte()),
            "gruvbox" => Some(Self::gruvbox()),
            "nord" => Some(Self::nord()),
            "flexoki-light" => Some(Self::flexoki_light()),
            "rose-pine" => Some(Self::rose_pine()),
            "vantablack" => Some(Self::vantablack()),
            "white" => Some(Self::white()),
            _ => None,
        }
    }

    /// Resolves the paired Pocket neutral palette for `mode` + `system_is_light`.
    #[inline]
    pub const fn pocket_for_mode(mode: ThemeMode, system_is_light: bool) -> Self {
        if mode.is_light(system_is_light) {
            Self::pocket_neutral_light()
        } else {
            Self::pocket_neutral()
        }
    }

    /// Applies CSS `--o-*` token overrides onto this palette specification.
    ///
    /// Returns the list of token keys that were recognized and applied.
    pub fn apply_css_tokens<'a, I>(&mut self, tokens: I) -> Vec<String>
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let mut applied = Vec::new();
        for (token, raw) in tokens {
            let Some(rgb) = parse_css_hex_color(raw) else {
                continue;
            };
            let matched = match token {
                "--o-bg" => {
                    self.bg = rgb;
                    true
                }
                "--o-bg-dark" => {
                    self.bg_dark = rgb;
                    true
                }
                "--o-bg-darker" => {
                    self.bg_darker = rgb;
                    true
                }
                "--o-bg-light" => {
                    self.bg_light = rgb;
                    true
                }
                "--o-fg" => {
                    self.fg = rgb;
                    true
                }
                "--o-fg-dim" => {
                    self.fg_dim = rgb;
                    true
                }
                "--o-fg-light" => {
                    self.fg_light = rgb;
                    true
                }
                "--o-fg-bright" => {
                    self.fg_bright = rgb;
                    true
                }
                "--o-accent" => {
                    self.accent = rgb;
                    self.accent_hue = AccentHue::Palette;
                    true
                }
                "--o-selection" => {
                    self.selection = rgb;
                    true
                }
                "--o-red" => {
                    self.red = rgb;
                    true
                }
                "--o-yellow" => {
                    self.yellow = rgb;
                    true
                }
                "--o-orange" => {
                    self.brand = rgb;
                    true
                }
                "--o-green" => {
                    self.green = rgb;
                    true
                }
                "--o-cyan" => {
                    self.cyan = rgb;
                    true
                }
                "--o-blue" => {
                    self.blue = rgb;
                    true
                }
                "--o-magenta" => {
                    self.magenta = rgb;
                    true
                }
                _ => false,
            };
            if matched {
                applied.push(token.to_string());
            }
        }
        applied
    }

    /// Exports this palette's `--o-*` tokens as `#rrggbb` strings.
    pub fn to_css_tokens(&self) -> BTreeMap<&'static str, String> {
        let hex = |v: u32| format!("#{v:06x}");
        BTreeMap::from([
            ("--o-bg", hex(self.bg)),
            ("--o-bg-dark", hex(self.bg_dark)),
            ("--o-bg-darker", hex(self.bg_darker)),
            ("--o-bg-light", hex(self.bg_light)),
            ("--o-fg", hex(self.fg)),
            ("--o-fg-dim", hex(self.fg_dim)),
            ("--o-fg-light", hex(self.fg_light)),
            ("--o-fg-bright", hex(self.fg_bright)),
            ("--o-accent", hex(self.accent)),
            ("--o-selection", hex(self.selection)),
            ("--o-red", hex(self.red)),
            ("--o-yellow", hex(self.yellow)),
            ("--o-orange", hex(self.brand)),
            ("--o-green", hex(self.green)),
            ("--o-cyan", hex(self.cyan)),
            ("--o-blue", hex(self.blue)),
            ("--o-magenta", hex(self.magenta)),
        ])
    }
}
