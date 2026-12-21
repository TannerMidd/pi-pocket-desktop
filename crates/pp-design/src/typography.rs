//! Typography scale, bundled font contracts (Geist, JetBrains Mono, NerdFontsSymbolsMono,
//! plus optional theme families), and pure ligature / family-stack resolution.

use rune::TextStyle;
use serde::{Deserialize, Serialize};

use crate::tokens::{SpacingScale, ThemeLook};

/// Minimum reading text size in points (`web/theme.js` `MIN_TEXT`).
pub const MIN_TEXT_SIZE: f32 = 10.0;
/// Maximum reading text size in points (`web/theme.js` `MAX_TEXT`).
pub const MAX_TEXT_SIZE: f32 = 32.0;
/// Quantization step for reading text size (`web/theme.js` `STEP_TEXT`), keeping glyph atlases bounded.
pub const TEXT_SIZE_STEP: f32 = 0.5;
/// Default reading text size in points (`web/theme.js` `DEFAULTS.text`).
pub const DEFAULT_TEXT_SIZE: f32 = 15.0;
/// Base monospace code size ratio relative to conversation body text (`web/style.css:2621`, `5 / 6`).
pub const CODE_SCALE: f32 = 5.0 / 6.0;
/// Pocket look reply code block size ratio (`web/themes/pocket/theme.css:2180`, `0.87`).
pub const POCKET_CODE_SCALE: f32 = 0.87;

/// Primary sans-serif family name (`Pocket Sans` in `web/style.css:55`).
pub const SANS_PRIMARY: &str = "Geist";
/// Primary monospace family name (`Pocket Mono` in `web/style.css:48`).
pub const MONO_PRIMARY: &str = "JetBrains Mono";
/// Monospace Nerd Font symbol fallback family (`Pocket Nerd Symbols` in `web/style.css:76`).
pub const NERD_SYMBOLS_FAMILY: &str = "Symbols Nerd Font Mono";

/// Canonical default Rune sans family fallback stack matching `web/style.css:334`.
pub const DEFAULT_SANS_STACK: &str = "Geist, Inter, ui-sans-serif, system-ui, sans-serif";
/// Canonical default Rune mono family fallback stack matching `web/style.css:331-333`.
pub const DEFAULT_MONO_STACK: &str =
    "JetBrains Mono, Symbols Nerd Font Mono, IBM Plex Mono, ui-monospace, monospace";

/// Default `(sans, mono)` tuple suitable for `rune::AppSpec::families`.
pub const DEFAULT_FAMILIES: (&str, &str) = (DEFAULT_SANS_STACK, DEFAULT_MONO_STACK);

/// Generic CSS family names that do not receive OpenType feature overrides.
pub const GENERIC_FAMILIES: [&str; 6] = [
    "system-ui",
    "ui-sans-serif",
    "ui-monospace",
    "sans-serif",
    "monospace",
    "serif",
];

/// Provenance, weight range, and embedded WOFF2 bytes for one bundled font face.
#[derive(Clone, Copy, Debug)]
pub struct FontAsset {
    pub id: &'static str,
    pub web_alias: &'static str,
    pub family: &'static str,
    pub weight_min: u16,
    pub weight_max: u16,
    pub italic: bool,
    pub unicode_range: Option<&'static str>,
    pub license: &'static str,
    pub license_file: &'static str,
    pub bytes: &'static [u8],
}

/// Core Pi Pocket font assets (Geist, JetBrains Mono upright & italic, NerdFontsSymbolsMono).
pub const CORE_FONT_ASSETS: &[FontAsset] = &[
    FontAsset {
        id: "geist-variable",
        web_alias: "Pocket Sans",
        family: SANS_PRIMARY,
        weight_min: 100,
        weight_max: 900,
        italic: false,
        unicode_range: None,
        license: "SIL Open Font License 1.1",
        license_file: "assets/fonts/Geist-OFL.txt",
        bytes: include_bytes!("../../../assets/fonts/Geist.woff2"),
    },
    FontAsset {
        id: "jetbrains-mono-variable",
        web_alias: "Pocket Mono",
        family: MONO_PRIMARY,
        weight_min: 100,
        weight_max: 800,
        italic: false,
        unicode_range: None,
        license: "SIL Open Font License 1.1",
        license_file: "assets/fonts/JetBrainsMono-OFL.txt",
        bytes: include_bytes!("../../../assets/fonts/JetBrainsMono.woff2"),
    },
    FontAsset {
        id: "jetbrains-mono-italic-variable",
        web_alias: "Pocket Mono",
        family: MONO_PRIMARY,
        weight_min: 100,
        weight_max: 800,
        italic: true,
        unicode_range: None,
        license: "SIL Open Font License 1.1",
        license_file: "assets/fonts/JetBrainsMono-OFL.txt",
        bytes: include_bytes!("../../../assets/fonts/JetBrainsMono-Italic.woff2"),
    },
    FontAsset {
        id: "nerd-fonts-symbols-mono",
        web_alias: "Pocket Nerd Symbols",
        family: NERD_SYMBOLS_FAMILY,
        weight_min: 400,
        weight_max: 400,
        italic: false,
        unicode_range: Some("U+E000-F8FF, U+F0000-F1AF0"),
        license: "MIT + upstream icon-set licenses (see NerdFonts-README.txt)",
        license_file: "assets/fonts/NerdFonts-LICENSE.txt",
        bytes: include_bytes!("../../../assets/fonts/NerdFontsSymbolsMono.woff2"),
    },
];

/// Optional bundled theme fonts (Fira Code VF, Iosevka 6 weights/italics).
pub const OPTIONAL_FONT_ASSETS: &[FontAsset] = &[
    FontAsset {
        id: "fira-code-vf",
        web_alias: "Pocket Fira Code",
        family: "Fira Code",
        weight_min: 300,
        weight_max: 700,
        italic: false,
        unicode_range: None,
        license: "SIL Open Font License 1.1",
        license_file: "assets/fonts/FiraCode-OFL.txt",
        bytes: include_bytes!("../../../assets/fonts/FiraCode-VF.woff2"),
    },
    FontAsset {
        id: "iosevka-regular",
        web_alias: "Pocket Iosevka",
        family: "Iosevka",
        weight_min: 400,
        weight_max: 400,
        italic: false,
        unicode_range: None,
        license: "SIL Open Font License 1.1",
        license_file: "assets/fonts/Iosevka-OFL.txt",
        bytes: include_bytes!("../../../assets/fonts/Iosevka-Regular.woff2"),
    },
    FontAsset {
        id: "iosevka-italic",
        web_alias: "Pocket Iosevka",
        family: "Iosevka",
        weight_min: 400,
        weight_max: 400,
        italic: true,
        unicode_range: None,
        license: "SIL Open Font License 1.1",
        license_file: "assets/fonts/Iosevka-OFL.txt",
        bytes: include_bytes!("../../../assets/fonts/Iosevka-Italic.woff2"),
    },
    FontAsset {
        id: "iosevka-semibold",
        web_alias: "Pocket Iosevka",
        family: "Iosevka",
        weight_min: 600,
        weight_max: 600,
        italic: false,
        unicode_range: None,
        license: "SIL Open Font License 1.1",
        license_file: "assets/fonts/Iosevka-OFL.txt",
        bytes: include_bytes!("../../../assets/fonts/Iosevka-SemiBold.woff2"),
    },
    FontAsset {
        id: "iosevka-semibold-italic",
        web_alias: "Pocket Iosevka",
        family: "Iosevka",
        weight_min: 600,
        weight_max: 600,
        italic: true,
        unicode_range: None,
        license: "SIL Open Font License 1.1",
        license_file: "assets/fonts/Iosevka-OFL.txt",
        bytes: include_bytes!("../../../assets/fonts/Iosevka-SemiBoldItalic.woff2"),
    },
    FontAsset {
        id: "iosevka-bold",
        web_alias: "Pocket Iosevka",
        family: "Iosevka",
        weight_min: 700,
        weight_max: 700,
        italic: false,
        unicode_range: None,
        license: "SIL Open Font License 1.1",
        license_file: "assets/fonts/Iosevka-OFL.txt",
        bytes: include_bytes!("../../../assets/fonts/Iosevka-Bold.woff2"),
    },
    FontAsset {
        id: "iosevka-bold-italic",
        web_alias: "Pocket Iosevka",
        family: "Iosevka",
        weight_min: 700,
        weight_max: 700,
        italic: true,
        unicode_range: None,
        license: "SIL Open Font License 1.1",
        license_file: "assets/fonts/Iosevka-OFL.txt",
        bytes: include_bytes!("../../../assets/fonts/Iosevka-BoldItalic.woff2"),
    },
];

/// Returns raw WOFF2 slices for the core font stack (`Geist`, `JetBrains Mono`, `NerdFontsSymbolsMono`).
pub fn core_font_bytes() -> Vec<&'static [u8]> {
    CORE_FONT_ASSETS.iter().map(|a| a.bytes).collect()
}

/// Returns raw WOFF2 slices for all bundled fonts (core + optional theme families).
pub fn all_font_bytes() -> Vec<&'static [u8]> {
    CORE_FONT_ASSETS
        .iter()
        .chain(OPTIONAL_FONT_ASSETS.iter())
        .map(|a| a.bytes)
        .collect()
}

/// Code ligature preference (`--ligatures` in `web/style.css:330`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CodeLigaturesPref {
    #[default]
    Theme,
    On,
    Off,
}

/// Pure, `thread_local!`-free font stack and OpenType ligature resolution.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontConfig {
    pub sans: String,
    pub mono: String,
    pub ligatures: bool,
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            sans: DEFAULT_SANS_STACK.to_string(),
            mono: DEFAULT_MONO_STACK.to_string(),
            ligatures: false,
        }
    }
}

impl FontConfig {
    /// Resolves effective sans/mono family stacks and ligatures from optional theme overrides.
    pub fn resolve(
        theme_sans: Option<&str>,
        theme_mono: Option<&str>,
        pref: CodeLigaturesPref,
        theme_ligatures: bool,
    ) -> Self {
        let ligatures = match pref {
            CodeLigaturesPref::On => true,
            CodeLigaturesPref::Off => false,
            CodeLigaturesPref::Theme => theme_ligatures,
        };
        Self {
            sans: build_family_stack(theme_sans, DEFAULT_SANS_STACK),
            mono: build_family_stack(theme_mono, DEFAULT_MONO_STACK),
            ligatures,
        }
    }

    /// OpenType feature settings string matching web `* { font-variant-ligatures: ... }`.
    #[inline]
    pub const fn feature_settings(&self) -> &'static str {
        if self.ligatures {
            "'calt' 1, 'liga' 1"
        } else {
            "'calt' 0, 'liga' 0, 'clig' 0, 'dlig' 0"
        }
    }

    /// Iterates over every non-generic family name in `sans` and `mono`.
    pub fn named_families(&self) -> impl Iterator<Item = &str> {
        self.sans
            .split(',')
            .chain(self.mono.split(','))
            .map(|family| family.trim().trim_matches('"'))
            .filter(|family| !family.is_empty() && !GENERIC_FAMILIES.contains(family))
    }
}

/// Maps a Pi Pocket web `@font-face` alias (e.g. `"Pocket Sans"`, `"Pocket Mono"`,
/// `"Pocket Nerd Symbols"`) to its bundled native family name.
pub fn map_web_font_alias(family: &str) -> Option<&'static str> {
    match family.trim().trim_matches('"') {
        "Pocket Sans" => Some(SANS_PRIMARY),
        "Pocket Inter" => Some("Inter"),
        "Pocket Mono" => Some(MONO_PRIMARY),
        "Pocket Nerd Symbols" => Some(NERD_SYMBOLS_FAMILY),
        "Pocket Fira Code" => Some("Fira Code"),
        "Pocket IBM Plex Mono" => Some("IBM Plex Mono"),
        "Pocket Iosevka" => Some("Iosevka"),
        _ => None,
    }
}

/// Prepends one or more comma-separated sanitized family overrides ahead of `fallback_stack`
/// without duplicating families already present in `fallback_stack`.
pub fn build_family_stack(override_family: Option<&str>, fallback_stack: &str) -> String {
    let Some(raw) = override_family.map(str::trim).filter(|s| !s.is_empty()) else {
        return fallback_stack.to_string();
    };

    let fallback_items: Vec<&str> = fallback_stack
        .split(',')
        .map(|s| s.trim().trim_matches('"'))
        .filter(|s| !s.is_empty())
        .collect();

    let mut prepended: Vec<String> = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let resolved = if let Some(mapped) = map_web_font_alias(part) {
            mapped.to_string()
        } else if GENERIC_FAMILIES.contains(&part) {
            part.to_string()
        } else {
            let clean: String = part
                .chars()
                .filter(|c| !matches!(c, '"' | '\'' | ';' | '\\') && !c.is_control())
                .collect();
            let clean = clean.trim();
            if clean.is_empty() {
                continue;
            }
            clean.to_string()
        };

        let already_present = fallback_items
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&resolved))
            || prepended.iter().any(|p| p.eq_ignore_ascii_case(&resolved));
        if !already_present {
            prepended.push(resolved);
        }
    }

    if prepended.is_empty() {
        fallback_stack.to_string()
    } else {
        format!("{}, {fallback_stack}", prepended.join(", "))
    }
}

/// Clamps and quantizes a conversation text size to `10.0..=32.0` in `0.5pt` steps,
/// returning `15.0` for non-finite inputs (`web/theme.js:29-37`).
#[inline]
pub fn conversation_text_size(raw: f32) -> f32 {
    if !raw.is_finite() {
        return DEFAULT_TEXT_SIZE;
    }
    let snapped = (raw / TEXT_SIZE_STEP).round() * TEXT_SIZE_STEP;
    snapped.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
}

/// Semantic unscaled chrome typography roles (fixed at `1.0x`, independent of conversation zoom).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeScale {
    /// Dialog / sheet / workspace titles (`17/24 w600`).
    pub title: TextStyle,
    /// Section headings (`14/20 w600`).
    pub section: TextStyle,
    /// Standard UI labels & controls (`13/20 w440`).
    pub ui: TextStyle,
    /// Emphasized UI labels & buttons (`13/20 w530`).
    pub ui_medium: TextStyle,
    /// Single-line compact controls (`13/16 w440`).
    pub ui_compact: TextStyle,
    /// Secondary captions & hints (`12/16 w440`).
    pub small: TextStyle,
    /// Emphasized small labels (`12/16 w520`).
    pub small_medium: TextStyle,
    /// Monospace timestamps, paths, counts (`11.5/15 mono w440`).
    pub metadata: TextStyle,
    /// Keyboard shortcut caps (`11/14 mono w520`).
    pub keycap: TextStyle,
    /// Compact pills & badges (`10/12 w600`).
    pub badge: TextStyle,
    /// Assistant display headline on wide viewports `>= 700pt` (`48/54 w500`).
    pub display: TextStyle,
    /// Assistant display headline on narrow viewports `< 700pt` (`35/40 w500`).
    pub display_compact: TextStyle,
}

impl TypeScale {
    pub const fn chrome() -> Self {
        Self {
            title: TextStyle::new(17.0, 600.0).lh(24.0),
            section: TextStyle::new(14.0, 600.0).lh(20.0),
            ui: TextStyle::new(13.0, 440.0).lh(20.0),
            ui_medium: TextStyle::new(13.0, 530.0).lh(20.0),
            ui_compact: TextStyle::new(13.0, 440.0).lh(16.0),
            small: TextStyle::new(12.0, 440.0).lh(16.0),
            small_medium: TextStyle::new(12.0, 520.0).lh(16.0),
            metadata: TextStyle::new(11.5, 440.0).mono().lh(15.0),
            keycap: TextStyle::new(11.0, 520.0).mono().lh(14.0),
            badge: TextStyle::new(10.0, 600.0).lh(12.0),
            display: TextStyle::new(48.0, 500.0).lh(54.0),
            display_compact: TextStyle::new(35.0, 500.0).lh(40.0),
        }
    }

    /// Selects responsive display typography (`48pt` at `>= 700pt`, `35pt` below).
    #[inline]
    pub const fn display_for_width(self, viewport_w: f32) -> TextStyle {
        if viewport_w >= 700.0 {
            self.display
        } else {
            self.display_compact
        }
    }

    /// Conversation reading prose style, honoring quantized text size and look/density leading.
    #[inline]
    pub fn conversation_body(raw_size: f32, space: SpacingScale) -> TextStyle {
        let size = conversation_text_size(raw_size);
        TextStyle::new(size, 440.0).lh((size * space.leading).round())
    }

    /// Emphasized conversation prose style.
    #[inline]
    pub fn conversation_body_medium(raw_size: f32, space: SpacingScale) -> TextStyle {
        let size = conversation_text_size(raw_size);
        TextStyle::new(size, 560.0).lh((size * space.leading).round())
    }

    /// Conversation code block style (`size * 5/6`, `lh = size * 1.25`, matching `web/style.css:2621`).
    #[inline]
    pub fn conversation_code(raw_size: f32) -> TextStyle {
        let size = conversation_text_size(raw_size);
        TextStyle::new(size * CODE_SCALE, 440.0)
            .mono()
            .lh((size * 1.25).round())
    }

    /// Look-aware conversation code block style: Pocket uses `0.87 * size` (`web/themes/pocket/theme.css:2180`),
    /// Lantern uses the base `5 / 6` scale (`web/style.css:2621`), both at `1.5×` line-height.
    #[inline]
    pub fn conversation_code_for_look(raw_size: f32, look: ThemeLook) -> TextStyle {
        let size = conversation_text_size(raw_size);
        let scale = match look {
            ThemeLook::Pocket => POCKET_CODE_SCALE,
            ThemeLook::Lantern => CODE_SCALE,
        };
        let code_size = size * scale;
        TextStyle::new(code_size, 440.0)
            .mono()
            .lh((code_size * 1.5).round())
    }
}
