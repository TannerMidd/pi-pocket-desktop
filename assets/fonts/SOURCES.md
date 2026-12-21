# Bundled theme fonts

Copied from Pi Pocket's `web/fonts/` (X-217) so every server theme family in
`THEME_TEXT_FONTS` resolves without requiring system fonts. Inter and IBM Plex
Mono are already bundled via `rune_theme_opencode::FONTS`.

## Licenses

Four text families are licensed under the SIL Open Font License, Version 1.1, and the Nerd Fonts symbols are under MIT (plus upstream icon-set licenses documented in `NerdFonts-README.txt`):

- **Geist** — `Geist-OFL.txt`
- **JetBrains Mono** — `JetBrainsMono-OFL.txt` (from `web/fonts/OFL.txt`)
- **Fira Code** — `FiraCode-OFL.txt`
- **Iosevka** — `Iosevka-OFL.txt` (subset to drop unused `ss`/`cv` stylistic variants, keeping every character and name record, matching `pi-pocket/web/fonts/SOURCES.md`)
- **Symbols Nerd Font Mono** — `NerdFonts-LICENSE.txt` and `NerdFonts-README.txt` (Nerd Fonts v3.5.1 `SymbolsNerdFontMono-Regular.ttf`, subset to PUA icon ranges `U+E000-F8FF`, `U+F0000-F1AF0`, matching `pi-pocket/web/fonts/SOURCES.md`)

## Files and SHA-256

| File | Bytes | SHA-256 |
|---|---:|---|
| `Geist.woff2` | 69652 | `a369fcf5628ea2aa4e1b9e2ec6a5b3624e365bda588e1f0f2f12b564f728fbb8` |
| `JetBrainsMono.woff2` | 113672 | `31ec365b93e4bad6f202ce23352a56d01ca4462b2afc782ed2cf6fa42ca9ac0e` |
| `JetBrainsMono-Italic.woff2` | 123160 | `76a805b6ea613ce2e3973f1bac6fa29db23116b2881390b59247d22890844ecc` |
| `FiraCode-VF.woff2` | 113088 | `408e876a202f15ea6ee307a70a65cf40ceb222c589a0b17e0a3a371db96dd49f` |
| `Iosevka-Regular.woff2` | 255940 | `187a01ab6b2fb44d1b3cff768c079daa48ecba49f8a32ead8499b7333414f751` |
| `Iosevka-Italic.woff2` | 292544 | `6da879a8418c4468e4d40c7c59b4e37d60be5cd64276574355873b1d92c14e73` |
| `Iosevka-SemiBold.woff2` | 254316 | `baa2e7851f9cdc14ce6df543e4a61b94f81a8a418b3824e86580073884fc8152` |
| `Iosevka-SemiBoldItalic.woff2` | 292276 | `1771884aa8087711bf423eda72136ed1ac0fc1589479873c8cbd38bf994dcd17` |
| `Iosevka-Bold.woff2` | 254988 | `4456f039689dff41e712108d32cff333c1d87fb96fb093a6ef02c895fdd0f111` |
| `Iosevka-BoldItalic.woff2` | 292552 | `43044061a40578d1e7b6d22c75798de0b85de5cfec3f8fd93208be445eb613b3` |
| `NerdFontsSymbolsMono.woff2` | 1167148 | `6874ea10824785e9e6fd88a6dae5cfb663945dd09e151c3c2e329064d89d9752` |

Total embedded font bytes: 3,229,336 bytes (~3.08 MiB).
