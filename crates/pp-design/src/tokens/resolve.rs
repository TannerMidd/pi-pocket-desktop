//! Pure theme resolution (`ThemeSpec -> ResolvedTheme`), `rune_kit::Kit` construction,
//! and split invalidation keys (`ChromeThemeKey`, `ReadingThemeKey`, `MotionKey`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rune::{Color, HelpLook, TextStyle};
use rune_kit::{
    Kit, PaletteFocus, PaletteSeed, Radius, ScrollBarStyle, StateColors, TextRoles,
    TooltipAppearance, TooltipStyle,
};

use crate::layout::ColumnWidth;
use crate::motion::{MotionPolicy, MotionPref};
use crate::typography::TypeScale;

use super::color::{
    WCAG_AA_TEXT, WCAG_AA_UI, color_u32, composite_over, contrast_ratio, contrasting_ink,
    ensure_contrast, ensure_contrast_on_all, mix_oklab, mix_srgb, oklch_from, relative_luminance,
};
use super::palette::{AccentHue, PaletteSpec, ThemeLook, ThemeMode};
use super::scale::{Density, ElevationScale, RadiusScale, SpacingScale};
use super::{
    AccentTokens, BorderTokens, DesignTokens, InkTokens, StatusTokens, SurfaceTokens, SyntaxTokens,
};

/// Complete pure input specification for resolving a theme (zero `thread_local!` reads).
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeSpec {
    pub palette: PaletteSpec,
    pub look: ThemeLook,
    pub mode: ThemeMode,
    pub system_is_light: bool,
    pub density: Density,
    pub motion_pref: MotionPref,
    pub system_reduced_motion: bool,
    pub tiled: bool,
    pub stamp: String,
}

impl Default for ThemeSpec {
    fn default() -> Self {
        Self::pocket_dark()
    }
}

impl ThemeSpec {
    pub fn pocket_dark() -> Self {
        Self {
            palette: PaletteSpec::pocket_neutral(),
            look: ThemeLook::Pocket,
            mode: ThemeMode::Dark,
            system_is_light: false,
            density: Density::Comfortable,
            motion_pref: MotionPref::Auto,
            system_reduced_motion: false,
            tiled: true,
            stamp: "pocket-neutral".into(),
        }
    }

    pub fn pocket_light() -> Self {
        Self {
            palette: PaletteSpec::pocket_neutral_light(),
            look: ThemeLook::Pocket,
            mode: ThemeMode::Light,
            system_is_light: true,
            density: Density::Comfortable,
            motion_pref: MotionPref::Auto,
            system_reduced_motion: false,
            tiled: true,
            stamp: "pocket-neutral-light".into(),
        }
    }

    pub fn lantern() -> Self {
        Self {
            palette: PaletteSpec::lantern(),
            look: ThemeLook::Lantern,
            mode: ThemeMode::Dark,
            system_is_light: false,
            density: Density::Comfortable,
            motion_pref: MotionPref::Auto,
            system_reduced_motion: false,
            tiled: true,
            stamp: "lantern".into(),
        }
    }

    pub fn tokyo_night(look: ThemeLook) -> Self {
        Self {
            palette: PaletteSpec::tokyo_night(),
            look,
            mode: ThemeMode::Dark,
            system_is_light: false,
            density: Density::Comfortable,
            motion_pref: MotionPref::Auto,
            system_reduced_motion: false,
            tiled: true,
            stamp: "tokyo-night".into(),
        }
    }

    /// Resolves a paired built-in theme by ID, automatically choosing the light or dark half
    /// when `mode` is [`ThemeMode::Auto`] and `system_is_light` changes.
    pub fn from_palette_id(
        id: &str,
        look: ThemeLook,
        mode: ThemeMode,
        system_is_light: bool,
    ) -> Self {
        let palette = PaletteSpec::by_id(id, mode, system_is_light)
            .unwrap_or_else(|| PaletteSpec::pocket_for_mode(mode, system_is_light));
        Self {
            palette,
            look,
            mode,
            system_is_light,
            density: Density::Comfortable,
            motion_pref: MotionPref::Auto,
            system_reduced_motion: false,
            tiled: true,
            stamp: format!("{id}:{}:{}", look.id(), palette.is_light),
        }
    }

    pub fn with_density(mut self, density: Density) -> Self {
        self.density = density;
        self
    }

    pub fn with_motion(mut self, pref: MotionPref, system_reduced: bool) -> Self {
        self.motion_pref = pref;
        self.system_reduced_motion = system_reduced;
        self
    }

    pub fn with_tiled(mut self, tiled: bool) -> Self {
        self.tiled = tiled;
        self
    }

    /// Computes a deterministic 64-bit content hash for caching without allocating.
    pub fn content_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.palette.hash(&mut h);
        self.look.hash(&mut h);
        self.mode.hash(&mut h);
        self.system_is_light.hash(&mut h);
        self.density.hash(&mut h);
        self.motion_pref.hash(&mut h);
        self.system_reduced_motion.hash(&mut h);
        self.tiled.hash(&mut h);
        self.stamp.hash(&mut h);
        h.finish()
    }
}

/// Split invalidation key for shell chrome (rail, sidebar, topbar, tabs, status line).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChromeThemeKey {
    pub palette_hash: u64,
    pub look: ThemeLook,
    pub is_light: bool,
    pub tiled: bool,
    pub density: Density,
    pub motion: MotionKey,
}

/// Split invalidation key for conversation reading views (transcript, composer width, diffs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ReadingThemeKey {
    pub chrome: ChromeThemeKey,
    pub font_size_bits: u32,
    pub column_width: ColumnWidth,
}

/// Split invalidation key for motion policy changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MotionKey {
    pub pref: MotionPref,
    pub reduced: bool,
    pub fluid: bool,
}

impl From<MotionPolicy> for MotionKey {
    fn from(policy: MotionPolicy) -> Self {
        Self {
            pref: policy.pref,
            reduced: policy.is_reduced(),
            fluid: policy.is_fluid(),
        }
    }
}

/// Resolved theme containing `Copy` [`DesignTokens`], configured [`rune_kit::Kit`], and split memo keys.
#[derive(Clone)]
pub struct ResolvedTheme {
    pub tokens: DesignTokens,
    pub kit: Kit,
    pub chrome_key: ChromeThemeKey,
    pub content_hash: u64,
}

impl ResolvedTheme {
    #[inline]
    pub fn reading_key(&self, font_size: f32, column_width: ColumnWidth) -> ReadingThemeKey {
        ReadingThemeKey {
            chrome: self.chrome_key,
            font_size_bits: font_size.to_bits(),
            column_width,
        }
    }
}

/// Resolves a [`ThemeSpec`] into [`DesignTokens`] and a [`rune_kit::Kit`] in one pure pass.
pub fn resolve_theme(spec: &ThemeSpec) -> ResolvedTheme {
    let tokens = resolve_tokens(spec);
    let kit = build_kit(&tokens);
    let mut palette_hasher = DefaultHasher::new();
    spec.palette.hash(&mut palette_hasher);
    spec.stamp.hash(&mut palette_hasher);
    let chrome_key = ChromeThemeKey {
        palette_hash: palette_hasher.finish(),
        look: tokens.look,
        is_light: tokens.is_light,
        tiled: spec.tiled,
        density: spec.density,
        motion: MotionKey::from(tokens.motion),
    };
    ResolvedTheme {
        tokens,
        kit,
        chrome_key,
        content_hash: spec.content_hash(),
    }
}

/// Pure semantic token derivation matching `web/themes/pocket/theme.css`,
/// `web/themes/lantern/frame.css` + `direction.css`, and `web/style.css`,
/// calibrated with WCAG 2.1 AA contrast guarantees.
pub fn resolve_tokens(spec: &ThemeSpec) -> DesignTokens {
    let p = &spec.palette;
    let look = spec.look;
    let is_light = p.is_light;
    let is_pocket = look == ThemeLook::Pocket;
    let is_pocket_neutral_dark = !is_light && p.accent_hue == AccentHue::PocketNeutral;
    let is_pocket_neutral_light = is_light && p.accent_hue == AccentHue::PocketNeutralLight;

    let bg = color_u32(p.bg);
    let bg_dark = color_u32(p.bg_dark);
    let bg_darker = color_u32(p.bg_darker);
    let raw_body = color_u32(p.fg);
    let raw_text = color_u32(p.fg_bright);
    let o_accent = color_u32(p.accent);
    let o_brand = color_u32(p.brand);
    let o_red = color_u32(p.red);
    let o_yellow = color_u32(p.yellow);
    let o_green = color_u32(p.green);
    let o_cyan = color_u32(p.cyan);
    let o_blue = color_u32(p.blue);
    let o_magenta = color_u32(p.magenta);

    // 1. Surface planes
    let pane = bg;
    let (
        desk,
        panel,
        code_bg,
        field,
        card,
        card_2,
        raised,
        sheet,
        row_on,
        rail,
        hover,
        pressed,
        scrim,
        lip,
    ) = if is_pocket {
        let (
            step_rail,
            step_list,
            step_well,
            step_field,
            lift_card,
            lift_card_2,
            lift_raised,
            lift_sheet,
        ) = if is_pocket_neutral_light {
            (0.06, 0.03, 0.025, 0.0, 0.025, 0.055, 0.09, 0.0)
        } else if is_light {
            (0.10, 0.045, 0.025, 0.03, 0.035, 0.07, 0.11, 0.0)
        } else if is_pocket_neutral_dark {
            (0.48, 0.24, 0.26, 0.36, 0.055, 0.105, 0.165, 0.135)
        } else {
            (0.52, 0.26, 0.22, 0.36, 0.055, 0.105, 0.16, 0.135)
        };

        let desk = mix_oklab(bg, Color::BLACK, step_rail);
        let panel = mix_oklab(bg, Color::BLACK, step_list);
        let code_bg = mix_oklab(bg, Color::BLACK, step_well);
        let field = mix_oklab(bg, Color::BLACK, step_field);
        let card = mix_oklab(bg, raw_body, lift_card);
        let card_2 = mix_oklab(bg, raw_body, lift_card_2);
        let raised = mix_oklab(bg, raw_body, lift_raised);
        let sheet = mix_oklab(bg, raw_body, lift_sheet);
        let row_on = if is_pocket_neutral_light {
            mix_oklab(bg, raw_body, 0.07)
        } else if is_light {
            mix_oklab(bg, raw_body, 0.12)
        } else {
            card_2
        };
        // `.places-rail`: `color-mix(in oklab, var(--panel) 36%, var(--desk))`
        let rail = mix_oklab(desk, panel, 0.36);

        let hover_alpha = if is_pocket_neutral_light {
            0.05
        } else if is_light {
            0.06
        } else {
            0.07
        };
        let pressed_alpha = if is_pocket_neutral_light {
            0.10
        } else if is_light {
            0.12
        } else {
            0.15
        };
        let hover = raw_body.alpha(hover_alpha);
        let pressed = raw_body.alpha(pressed_alpha);
        let scrim = if is_light {
            raw_body.alpha(0.36)
        } else {
            desk.alpha(0.64)
        };
        let lip = Color::WHITE.alpha(if is_light { 0.75 } else { 0.065 });

        (
            desk, panel, code_bg, field, card, card_2, raised, sheet, row_on, rail, hover, pressed,
            scrim, lip,
        )
    } else {
        // Lantern look (`web/themes/lantern/frame.css` + `web/style.css` base).
        let desk = bg_darker;
        let panel = bg_dark;
        let code_bg = bg_dark;
        let card = mix_srgb(bg, raw_body, 0.04);
        let card_2 = mix_srgb(bg, raw_body, 0.08);
        let raised = mix_srgb(bg, raw_body, 0.12);
        let field = card;
        let sheet = card_2;
        let row_on = card_2;
        let rail = bg_dark;
        // Inherited from `web/style.css:195-196` (7% hover / 18% pressed in both dark and light).
        let hover = raw_body.alpha(0.07);
        let pressed = raw_body.alpha(0.18);
        let scrim = desk.alpha(0.60);
        let lip = Color::TRANSPARENT;

        (
            desk, panel, code_bg, field, card, card_2, raised, sheet, row_on, rail, hover, pressed,
            scrim, lip,
        )
    };

    let surface = SurfaceTokens {
        desk,
        rail,
        panel,
        pane,
        code_bg,
        field,
        card,
        card_2,
        raised,
        sheet,
        row_on,
        hover,
        pressed,
        scrim,
        lip,
    };

    // Content surfaces against which readable text must hold WCAG AA >= 4.5:1.
    let text_surfaces = [pane, panel, card, card_2, sheet];

    // 2. Typography & glyph inks
    let body = ensure_contrast_on_all(raw_body, &text_surfaces, WCAG_AA_TEXT, is_light);
    let text = ensure_contrast_on_all(raw_text, &text_surfaces, WCAG_AA_TEXT, is_light);

    let (mute_pct, faint_pct, glyph_pct): (f32, f32, f32) = if is_pocket {
        let mute: f32 = if is_pocket_neutral_light {
            0.66
        } else if is_light {
            0.88
        } else if is_pocket_neutral_dark {
            0.68
        } else {
            0.76
        };
        let glyph: f32 = if is_light { 0.56 } else { 0.52 };
        (mute, (mute - 0.06_f32).max(0.45), glyph)
    } else if is_light {
        (0.87, 0.68, 0.56)
    } else {
        // Lantern `direction.css:9-10`
        (0.78, 0.70, 0.54)
    };

    let muted_raw = mix_oklab(pane, raw_body, mute_pct);
    let muted = ensure_contrast_on_all(muted_raw, &text_surfaces, WCAG_AA_TEXT, is_light);

    let faint_raw = mix_oklab(pane, raw_body, faint_pct);
    let faint = ensure_contrast(faint_raw, pane, WCAG_AA_TEXT, is_light);

    let glyph_raw = mix_oklab(pane, raw_body, glyph_pct);
    let glyph = ensure_contrast_on_all(glyph_raw, &[pane, card], WCAG_AA_UI, is_light);

    let ink = InkTokens {
        text,
        body,
        muted,
        faint,
        glyph,
    };

    // 3. Borders & hairlines
    let (hair_a, hair_2_a, line_p, line_strong_p, edge_a) = if is_pocket {
        (0.07, 0.13, 0.11, 0.22, 0.20)
    } else {
        // Lantern (`frame.css:13` + `style.css:197-202`)
        (0.10, 0.17, if is_light { 0.15 } else { 0.13 }, 0.21, 0.25)
    };
    let hair = raw_body.alpha(hair_a);
    let hair_2 = raw_body.alpha(hair_2_a);
    let line = mix_srgb(pane, raw_body, line_p);
    let line_strong = mix_srgb(pane, raw_body, line_strong_p);
    let edge = raw_body.alpha(edge_a);
    // Interactive UI control border calibrated for WCAG 1.4.11 (>= 3.0:1 on pane/card/field).
    let control_ui =
        ensure_contrast_on_all(line_strong, &[pane, card, field], WCAG_AA_UI, is_light);

    // 4. Accents, brand, links, focus ring, and status colors
    let (
        raw_link,
        raw_accent,
        raw_fill,
        raw_fill_hover,
        raw_ink,
        raw_ok,
        raw_warn,
        raw_err,
        raw_spark,
    ) = if is_pocket {
        let hue = color_u32(p.accent_hue.rgb(p.accent));
        let pocket_ink = color_u32(0x14161b);

        let (accent_l, accent_c, hue_l, hue_c, fill_l, fill_c, explicit_ink) =
            match (p.accent_hue, is_light) {
                (AccentHue::PocketNeutralLight, _) => {
                    (0.52, 1.04, 0.52, 1.12, 0.56, 1.12, Some(Color::WHITE))
                }
                (AccentHue::PocketNeutral, false) => {
                    (0.74, 1.02, 0.74, 1.06, 0.72, 1.04, Some(pocket_ink))
                }
                (AccentHue::PocketNeutral, true) => {
                    (0.49, 1.25, 0.49, 1.25, 0.74, 1.0, Some(pocket_ink))
                }
                (AccentHue::Palette, true) => (0.49, 1.25, 0.49, 1.25, 0.74, 1.0, None),
                (AccentHue::Palette, false) => (0.76, 1.15, 0.76, 1.15, 0.74, 1.0, None),
            };

        let link = oklch_from(o_accent, accent_l, accent_c, None, 0.0);
        let accent = oklch_from(hue, hue_l, hue_c, None, 0.0);
        let fill = oklch_from(hue, fill_l, fill_c, None, 0.0);
        let fill_hover = if is_light {
            mix_oklab(fill, Color::BLACK, 0.10)
        } else {
            mix_oklab(fill, Color::WHITE, 0.12)
        };
        let accent_ink =
            explicit_ink.unwrap_or_else(|| oklch_from(hue, 0.20, 1.0, Some(0.02), 0.0));

        let (ok, warn, err, spark) = if is_light {
            let err_shift = if is_pocket_neutral_light { -14.0 } else { 0.0 };
            let err_l = if is_pocket_neutral_light { 0.48 } else { 0.50 };
            let err_c = if is_pocket_neutral_light { 1.25 } else { 1.10 };
            (
                oklch_from(o_green, 0.47, 1.05, None, 0.0),
                oklch_from(o_yellow, 0.48, 1.10, None, 0.0),
                oklch_from(o_red, err_l, err_c, None, err_shift),
                oklch_from(o_magenta, 0.50, 1.0, None, 0.0),
            )
        } else {
            let err_shift = if is_pocket_neutral_dark { -14.0 } else { 0.0 };
            let err_l = if is_pocket_neutral_dark { 0.71 } else { 0.75 };
            let err_c = if is_pocket_neutral_dark { 1.25 } else { 1.10 };
            (
                oklch_from(o_green, 0.80, 1.05, None, 0.0),
                oklch_from(o_yellow, 0.83, 1.12, None, 0.0),
                oklch_from(o_red, err_l, err_c, None, err_shift),
                o_magenta,
            )
        };

        (
            link, accent, fill, fill_hover, accent_ink, ok, warn, err, spark,
        )
    } else {
        // Lantern (`style.css` + `lantern/frame.css`)
        let (fill, ink_c) = if is_light {
            (mix_oklab(o_accent, raw_body, 0.24), Color::WHITE)
        } else {
            (o_accent, bg)
        };
        let fill_hover = mix_oklab(fill, raw_text, 0.15);
        let (ok, warn, err) = if is_light {
            (
                mix_oklab(o_green, raw_body, 0.22),
                mix_oklab(o_yellow, raw_body, 0.38),
                mix_oklab(o_red, raw_body, 0.15),
            )
        } else {
            (o_green, o_yellow, o_red)
        };
        (
            o_accent, o_accent, fill, fill_hover, ink_c, ok, warn, err, o_magenta,
        )
    };

    // Calibrate text-bearing accent/status colors for WCAG AA >= 4.5:1 on pane & card.
    let accent_surfaces = [pane, card];
    let link = ensure_contrast_on_all(raw_link, &accent_surfaces, WCAG_AA_TEXT, is_light);
    let accent = ensure_contrast_on_all(raw_accent, &accent_surfaces, WCAG_AA_TEXT, is_light);
    let ok = ensure_contrast_on_all(raw_ok, &accent_surfaces, WCAG_AA_TEXT, is_light);
    let warn = ensure_contrast_on_all(raw_warn, &accent_surfaces, WCAG_AA_TEXT, is_light);
    let err = ensure_contrast_on_all(raw_err, &accent_surfaces, WCAG_AA_TEXT, is_light);
    let spark = ensure_contrast_on_all(raw_spark, &accent_surfaces, WCAG_AA_TEXT, is_light);

    // Fill ink & hover/pressed states guaranteed >= 4.5:1.
    let fill = raw_fill;
    let fill_ink = if contrast_ratio(fill, raw_ink) >= WCAG_AA_TEXT {
        raw_ink
    } else {
        contrasting_ink(fill, desk, text)
    };
    let dark_fill = relative_luminance(fill) < relative_luminance(fill_ink);
    let fill_hover = ensure_contrast(raw_fill_hover, fill_ink, WCAG_AA_TEXT, dark_fill);
    let fill_pressed_raw = if is_light {
        mix_oklab(fill, text, 0.22)
    } else {
        mix_oklab(fill, desk, 0.14)
    };
    let fill_pressed = ensure_contrast(fill_pressed_raw, fill_ink, WCAG_AA_TEXT, dark_fill);

    let brand_src = if is_pocket { accent } else { o_brand };
    let brand = ensure_contrast_on_all(brand_src, &accent_surfaces, WCAG_AA_TEXT, is_light);
    let brand_ink = contrasting_ink(brand, desk, text);

    let focus_ring = ensure_contrast_on_all(link, &[pane, card, sheet], WCAG_AA_UI, is_light);
    let focus_soft = focus_ring.alpha(0.16);

    let (mark_fill, mark_fill_hover, mark_ink, mark_weight) = if is_pocket {
        (fill, fill_hover, fill_ink, 720.0)
    } else {
        (
            Color::TRANSPARENT,
            hover,
            mix_oklab(pane, o_brand, 0.82),
            400.0,
        )
    };
    let (count_fill, count_ink) = if is_pocket {
        (text, pane)
    } else {
        (fill, fill_ink)
    };

    let accent_tokens = AccentTokens {
        accent,
        fill,
        fill_hover,
        fill_pressed,
        ink: fill_ink,
        soft: accent.alpha(if is_pocket { 0.15 } else { 0.14 }),
        line: accent.alpha(if is_pocket { 0.52 } else { 0.50 }),
        brand,
        brand_soft: brand.alpha(if is_light { 0.13 } else { 0.14 }),
        brand_ink,
        link,
        focus_ring,
        focus_soft,
        spark,
        mark_fill,
        mark_fill_hover,
        mark_ink,
        mark_weight,
        count_fill,
        count_ink,
    };

    let wash_pct = if is_light { 0.045 } else { 0.055 };
    let status = StatusTokens {
        ok,
        ok_soft: ok.alpha(if is_pocket { 0.13 } else { 0.14 }),
        ok_wash: ok.alpha(wash_pct),
        ok_ink: contrasting_ink(ok, desk, text),
        warn,
        warn_soft: warn.alpha(if is_pocket { 0.12 } else { 0.10 }),
        warn_line: warn.alpha(if is_pocket { 0.52 } else { 0.42 }),
        warn_wash: warn.alpha(wash_pct),
        warn_ink: contrasting_ink(warn, desk, text),
        err,
        err_soft: err.alpha(if is_pocket { 0.13 } else { 0.14 }),
        err_line: err.alpha(if is_pocket { 0.52 } else { 0.50 }),
        err_wash: err.alpha(wash_pct),
        err_ink: contrasting_ink(err, desk, text),
    };

    // 5. Syntax colors (`style.css:231-237,370-376`), calibrated for ordinary text WCAG AA >= 4.5:1
    //    on `code_bg` (fenced code blocks) and `pane`/`card` (inline code).
    let syntax_surfaces = [code_bg, pane, card];
    let syntax_mix = |c: Color, light_keep: f32| {
        let base = if is_light {
            mix_oklab(raw_body, c, light_keep)
        } else {
            c
        };
        ensure_contrast_on_all(base, &syntax_surfaces, WCAG_AA_TEXT, is_light)
    };
    let syntax = SyntaxTokens {
        kw: syntax_mix(o_magenta, 0.50),
        str_: syntax_mix(o_green, 0.50),
        num: syntax_mix(o_brand, 0.50),
        fn_: syntax_mix(o_blue, 0.50),
        ty: syntax_mix(o_yellow, 0.40),
        op: syntax_mix(o_cyan, 0.50),
        tag: syntax_mix(o_red, 0.50),
    };

    let window_border = hair;
    let window_tiled = if is_pocket {
        raw_body.alpha(0.06)
    } else {
        hair
    };
    let window_active = if is_pocket { hair_2 } else { line_strong };
    let border = BorderTokens {
        hair,
        hair_2,
        line,
        line_strong,
        edge,
        control_ui,
        window: window_border,
        window_tiled,
        window_active,
    };

    let radius = RadiusScale::for_look(look);
    let space = SpacingScale::for_look_and_density(look, spec.density);
    let elevation = ElevationScale::derive(
        look,
        is_light,
        is_pocket_neutral_light,
        hair,
        hair_2,
        line,
        lip,
        focus_soft,
    );
    let motion = MotionPolicy::resolve(spec.motion_pref, spec.system_reduced_motion);

    DesignTokens {
        look,
        is_light,
        surface,
        ink,
        border,
        accent: accent_tokens,
        status,
        syntax,
        radius,
        space,
        elevation,
        motion,
    }
}

/// Builds a [`rune_kit::Kit`] configured to match `tokens` and attaches `tokens` via [`Kit::with_ext`].
pub fn build_kit(tokens: &DesignTokens) -> Kit {
    let t = *tokens;
    let seed = PaletteSeed {
        bg: t.surface.pane,
        fg: t.ink.body,
        accent: t.accent.fill,
    };
    let mut k = Kit::from_palette_focus(seed, PaletteFocus::Custom(t.accent.focus_ring));
    k.dark = !t.is_light;
    k.popover_escape = true;

    let blend = |c: Color| composite_over(c, t.surface.pane);
    let state_colors = |fg: Color, soft: Color| StateColors {
        bg: blend(soft),
        fg,
        border: mix_oklab(t.surface.pane, fg, 0.36),
        icon: fg,
    };

    k.c.page = t.surface.desk;
    k.c.bg_base = t.surface.pane;
    k.c.bg_deep = t.surface.code_bg;
    k.c.layer_01 = t.surface.card;
    k.c.layer_02 = t.surface.card_2;
    k.c.layer_03 = t.surface.raised;
    k.c.layer_04 = t.surface.sheet;
    k.c.bg_button_neutral = t.surface.card_2;
    k.c.bg_accent = t.accent.fill;
    k.c.submit_fg = t.accent.ink;
    k.c.submit_icon = t.accent.ink;

    k.c.text_base = t.ink.body;
    k.c.text_strong = t.ink.text;
    k.c.text_muted = t.ink.muted;
    k.c.text_weak = t.ink.muted;
    k.c.text_faint = t.ink.faint;
    k.c.text_accent = t.accent.link;
    k.c.std_text = t.ink.body;

    k.c.icon_base = t.ink.body;
    k.c.icon_muted = t.ink.muted;
    k.c.icon_faint = t.ink.glyph;
    k.c.icon_accent = t.accent.link;
    k.c.icon_weaker = t.ink.glyph;
    k.c.std_icon = t.ink.muted;
    k.c.std_icon_strong = t.ink.text;

    k.c.border_muted = blend(t.border.hair);
    k.c.border_base = blend(t.border.hair_2);
    k.c.border_strong = t.border.line_strong;
    k.c.border_focus = t.accent.focus_ring;
    k.c.border_weak = t.border.line;
    k.c.border_hover = t.border.control_ui;
    k.c.border_active = blend(t.border.window_active);
    k.c.std_border = blend(t.border.hair_2);

    k.c.hover = blend(t.surface.hover);
    k.c.pressed = blend(t.surface.pressed);
    k.c.scrim = t.surface.scrim;

    k.c.success = state_colors(t.status.ok, t.status.ok_soft);
    k.c.warning = state_colors(t.status.warn, t.status.warn_soft);
    k.c.danger = state_colors(t.status.err, t.status.err_soft);
    k.c.info = state_colors(t.accent.link, t.accent.soft);

    k.roles = TextRoles {
        meta: Some(t.ink.muted),
        link: Some(t.accent.link),
        code: None,
        added: Some(t.status.ok),
        removed: Some(t.status.err),
        error: Some(t.status.err),
    };

    k.radius = Radius {
        xs: t.radius.mark,
        sm: t.radius.row,
        md: t.radius.control,
        lg: t.radius.card,
        xl: t.radius.window,
    };

    let ty = TypeScale::chrome();
    k.ty.body = TextStyle::new(14.0, 440.0).lh(22.0);
    k.ty.body_medium = TextStyle::new(14.0, 560.0).lh(22.0);
    k.ty.ui = ty.ui;
    k.ty.ui_medium = ty.ui_medium;
    k.ty.ui_compact = ty.ui_compact;
    k.ty.mono = TextStyle::new(12.5, 440.0).mono().lh(18.0);

    k.with_ext(t)
}

/// Returns the styled tooltip [`HelpLook`] matching `tokens`.
pub fn tooltip_look(k: &Kit, t: &DesignTokens) -> HelpLook {
    TooltipStyle::from_kit(k, TooltipAppearance::Compact)
        .fill(t.surface.raised)
        .border(1.0, composite_over(t.border.hair_2, t.surface.raised))
        .ink(t.ink.text)
        .max_width(320.0)
        .help_look()
}

/// Resolves the scroll-bar resting thumb token (`border.hair_2`) for `backdrop` using an explicit
/// `blends_srgb` blend-space flag (pure equivalent of [`rune::theme::for_blend`]).
#[inline]
pub fn scroll_bar_thumb_for_blend(t: &DesignTokens, backdrop: Color, blends_srgb: bool) -> Color {
    if blends_srgb {
        t.border.hair_2
    } else {
        rune::theme::srgb_equivalent(t.border.hair_2, backdrop)
    }
}

/// Resolves the scroll-bar resting thumb token (`border.hair_2`) in Rune's active blend space
/// against `backdrop`.
#[inline]
pub fn scroll_bar_thumb_on(t: &DesignTokens, backdrop: Color) -> Color {
    rune::theme::for_blend(t.border.hair_2, backdrop)
}

/// Resolves the scroll-bar resting thumb token (`border.hair_2`) in Rune's active blend space
/// against `t.surface.pane`.
#[inline]
pub fn scroll_bar_thumb(t: &DesignTokens) -> Color {
    scroll_bar_thumb_on(t, t.surface.pane)
}

/// Returns the thin round scrollbar matching web `style.css` ("Thin round scrollbars"),
/// resolving its translucent `border.hair_2` thumb in Rune's active blend space against `backdrop`.
pub fn scroll_bar_style_on(t: &DesignTokens, backdrop: Color) -> ScrollBarStyle {
    let thumb = scroll_bar_thumb_on(t, backdrop);
    ScrollBarStyle::native(thumb, t.ink.muted)
        .webkit_parts(8.0, 2.0, 4.0)
        .inside()
        .always_visible()
}

/// Returns the thin round scrollbar matching web `style.css` ("Thin round scrollbars"),
/// resolving its translucent `border.hair_2` thumb in Rune's active blend space against
/// `t.surface.pane`.
pub fn scroll_bar_style(t: &DesignTokens) -> ScrollBarStyle {
    scroll_bar_style_on(t, t.surface.pane)
}
