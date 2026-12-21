//! Token parity, Theme API 1 contract, and full WCAG 2.1 AA contrast matrix tests.

use std::collections::HashSet;

use pp_design::tokens::{
    AccentHue, Density, OverrideAccess, PaletteSpec, RadiusScale, THEME_API, ThemeLook, ThemeMode,
    ThemeSpec, TokenSupport, WCAG_AA_TEXT, WCAG_AA_UI, WEB_TOKENS, classify_css_override,
    color_u32, composite_over, composite_over_for_blend, composite_over_linear, contrast_over,
    contrast_over_for_blend, contrast_ratio, contrasting_ink, delta_e_oklab, mix_oklab, oklch_from,
    resolve_theme, resolve_tokens, validate_css_overrides,
};
use pp_design::{BadgeTone, ColumnWidth, MotionPref};
use rune::Color;

#[test]
fn theme_api_1_contract_has_108_unique_tokens_and_validates_overrides() {
    assert_eq!(THEME_API, 1);
    assert_eq!(WEB_TOKENS.len(), 108);

    let mut seen = HashSet::new();
    for entry in WEB_TOKENS {
        assert!(
            entry.css_var.starts_with("--"),
            "invalid css var: {}",
            entry.css_var
        );
        assert!(
            seen.insert(entry.css_var),
            "duplicate token in contract: {}",
            entry.css_var
        );
        assert!(!entry.native_path.is_empty());
    }

    let report = validate_css_overrides([
        "--o-bg",
        "--sans",
        "--mono",
        "--ligatures",
        "--accent",
        "--card",
        "--r-sheet",
        "--ease-out",
        "--wallpaper",
        "--custom-unsupported-rule",
        "--o-bg", // duplicate deduplicated
    ]);
    assert_eq!(report.writable_palette, vec!["--o-bg"]);
    assert_eq!(
        report.writable_typography,
        vec!["--sans", "--mono", "--ligatures"]
    );
    assert_eq!(
        report.read_only_recognized,
        vec!["--accent", "--card", "--r-sheet", "--ease-out"]
    );
    assert_eq!(report.web_only, vec!["--wallpaper"]);
    assert_eq!(report.unknown, vec!["--custom-unsupported-rule"]);
    assert_eq!(
        report.writable(),
        vec!["--o-bg", "--sans", "--mono", "--ligatures"]
    );
    assert_eq!(
        report.non_writable_recognized(),
        vec![
            "--accent",
            "--card",
            "--r-sheet",
            "--ease-out",
            "--wallpaper"
        ]
    );

    // Recognized-but-read-only tokens are never conflated with unknown tokens or writable overrides.
    let accent_entry = classify_css_override("--accent").expect("--accent is recognized");
    assert_eq!(accent_entry.support, TokenSupport::Native);
    assert_eq!(accent_entry.access, OverrideAccess::ReadOnlyDerived);
    assert!(!accent_entry.is_writable());

    let wallpaper_entry = classify_css_override("--wallpaper").expect("--wallpaper is recognized");
    assert_eq!(wallpaper_entry.support, TokenSupport::WebOnly);
    assert_eq!(wallpaper_entry.access, OverrideAccess::WebOnly);
    assert!(!wallpaper_entry.is_writable());

    let bg_entry = classify_css_override("--o-bg").expect("--o-bg is recognized");
    assert_eq!(bg_entry.access, OverrideAccess::WritablePalette);
    assert!(bg_entry.is_writable());

    let sans_entry = classify_css_override("--sans").expect("--sans is recognized");
    assert_eq!(sans_entry.access, OverrideAccess::WritableTypography);
    assert!(sans_entry.is_writable());

    assert!(classify_css_override("--not-in-theme-api").is_none());

    // Exact bijection between WritablePalette contract entries and PaletteSpec::apply_css_tokens / to_css_tokens.
    let writable_palette_vars: HashSet<&str> = WEB_TOKENS
        .iter()
        .filter(|t| t.access == OverrideAccess::WritablePalette)
        .map(|t| t.css_var)
        .collect();
    let exported_palette = PaletteSpec::pocket_neutral().to_css_tokens();
    let exported_vars: HashSet<&str> = exported_palette.keys().copied().collect();
    assert_eq!(writable_palette_vars.len(), 17);
    assert_eq!(writable_palette_vars, exported_vars);

    let mut test_spec = PaletteSpec::pocket_neutral();
    let applied = test_spec.apply_css_tokens(WEB_TOKENS.iter().map(|t| (t.css_var, "#334455")));
    let applied_set: HashSet<&str> = applied.iter().map(String::as_str).collect();
    assert_eq!(
        applied_set, writable_palette_vars,
        "apply_css_tokens must accept exactly the WritablePalette contract tokens"
    );

    assert!(
        WEB_TOKENS
            .iter()
            .any(|t| t.css_var == "--o-fg-light" && t.support == TokenSupport::Native)
    );
    assert!(
        WEB_TOKENS
            .iter()
            .any(|t| t.css_var == "--window-ring" && t.support == TokenSupport::Native)
    );
}

#[test]
fn radius_scales_match_web_pocket_lantern_and_base_exactly() {
    let base = RadiusScale::base();
    assert_eq!(
        (
            base.mark,
            base.tag,
            base.seg,
            base.row,
            base.control,
            base.card,
            base.window,
            base.sheet,
            base.float,
            base.pill,
        ),
        (2.0, 4.0, 5.0, 6.0, 7.0, 8.0, 10.0, 12.0, 12.0, 999.0)
    );

    let pocket = RadiusScale::pocket();
    assert_eq!(
        (
            pocket.mark,
            pocket.tag,
            pocket.seg,
            pocket.row,
            pocket.control,
            pocket.card,
            pocket.window,
            pocket.window_tiled,
            pocket.sheet,
            pocket.float,
            pocket.pill,
        ),
        (
            3.0, 6.0, 7.0, 9.0, 10.0, 12.0, 14.0, 16.0, 16.0, 16.0, 999.0
        )
    );
    assert_eq!(pocket.effective_window(true, 1280.0), 16.0);
    assert_eq!(pocket.effective_window(true, 900.0), 14.0);
    assert_eq!(pocket.effective_window(false, 1440.0), 14.0);

    let lantern = RadiusScale::lantern();
    assert_eq!(
        (
            lantern.mark,
            lantern.tag,
            lantern.seg,
            lantern.row,
            lantern.control,
            lantern.card,
            lantern.window,
            lantern.window_tiled,
            lantern.sheet,
            lantern.float,
            lantern.pill,
        ),
        (3.0, 5.0, 6.0, 6.0, 8.0, 8.0, 10.0, 10.0, 12.0, 12.0, 999.0)
    );
}

#[test]
fn pocket_neutral_planes_and_coral_vs_blue_link_match_web_oklab_derivation() {
    let t = resolve_tokens(&ThemeSpec::pocket_dark());
    let bg = color_u32(0x14161b);
    let body = color_u32(0xdce1ea);

    // Exact Pocket neutral dark plane formulas from web/themes/pocket/theme.css:140-151
    let expected_desk = mix_oklab(bg, Color::BLACK, 0.48);
    let expected_panel = mix_oklab(bg, Color::BLACK, 0.24);
    let expected_code_bg = mix_oklab(bg, Color::BLACK, 0.26);
    let expected_field = mix_oklab(bg, Color::BLACK, 0.36);
    let expected_card = mix_oklab(bg, body, 0.055);
    let expected_card_2 = mix_oklab(bg, body, 0.105);
    let expected_raised = mix_oklab(bg, body, 0.165);
    let expected_sheet = mix_oklab(bg, body, 0.135);
    let expected_rail = mix_oklab(expected_desk, expected_panel, 0.36);

    for (name, actual, expected) in [
        ("desk", t.surface.desk, expected_desk),
        ("panel", t.surface.panel, expected_panel),
        ("code_bg", t.surface.code_bg, expected_code_bg),
        ("field", t.surface.field, expected_field),
        ("card", t.surface.card, expected_card),
        ("card_2", t.surface.card_2, expected_card_2),
        ("raised", t.surface.raised, expected_raised),
        ("sheet", t.surface.sheet, expected_sheet),
        ("rail", t.surface.rail, expected_rail),
    ] {
        let de = delta_e_oklab(actual, expected);
        assert!(de < 0.008, "{name} drifted in OKLab: deltaE={de}");
    }

    // Pocket neutral uses luminous warm coral for brand/accent fill, slate blue for link/focus,
    // and crimson-shifted error (`h - 14deg`) distinct from coral.
    let expected_coral_fill = oklch_from(color_u32(0xff7a5c), 0.72, 1.04, None, 0.0);
    assert!(delta_e_oklab(t.accent.fill, expected_coral_fill) < 0.008);
    assert!(
        delta_e_oklab(t.accent.accent, t.accent.link) > 0.15,
        "coral brand accent and slate-blue link/focus must stay clearly distinct"
    );
    assert!(
        delta_e_oklab(t.status.err, t.accent.accent) > 0.05,
        "crimson-shifted error must stay distinct from warm coral accent"
    );
    assert!(t.elevation.lift.shadow.is_some());
    assert!(t.elevation.lift.top_lip.is_some());
    // Web 0.36.10 Pocket tiled window border (6% body) and window ring (2px focus_soft + tiled rest shadow).
    assert!((t.border.window_tiled.a - 0.06).abs() < 1e-4);
    assert!((t.border.window.a - 0.07).abs() < 1e-4);
    assert_eq!(t.elevation.window_ring_width, 2.0);
    assert_eq!(t.elevation.window_ring_color, t.accent.focus_soft);
    assert!(t.elevation.window_tiled_shadow.is_some());
}

#[test]
fn lantern_stays_flat_at_rest_and_distinct_from_pocket() {
    let lantern = resolve_tokens(&ThemeSpec::lantern());
    let pocket = resolve_tokens(&ThemeSpec::pocket_dark());

    assert_eq!(lantern.look, ThemeLook::Lantern);
    assert!(lantern.elevation.lift.shadow.is_none());
    assert!(lantern.elevation.lift.top_lip.is_none());
    assert!(lantern.elevation.pop.shadow.is_some());
    assert_eq!(lantern.radius.window, 10.0);
    assert_eq!(lantern.space.gap_out, 6.0);
    assert_eq!(lantern.space.gap_in, 3.0);
    assert!((lantern.space.leading - 1.70).abs() < 0.001);
    assert_eq!(lantern.accent.mark_fill, Color::TRANSPARENT);
    assert_eq!(lantern.elevation.window_ring_width, 0.0);
    assert_eq!(lantern.elevation.window_ring_color, Color::TRANSPARENT);
    assert!(lantern.elevation.window_tiled_shadow.is_none());
    assert_ne!(lantern.surface.pane, pocket.surface.pane);

    // Lantern light inherits web/style.css:195-196 hover 7% / pressed 18%.
    let lantern_light = resolve_tokens(&ThemeSpec {
        palette: PaletteSpec::pocket_neutral_light(),
        look: ThemeLook::Lantern,
        mode: ThemeMode::Light,
        system_is_light: true,
        ..ThemeSpec::lantern()
    });
    assert!((lantern_light.surface.hover.a - 0.07).abs() < 1e-4);
    assert!((lantern_light.surface.pressed.a - 0.18).abs() < 1e-4);
}

#[test]
fn theme_mode_auto_tracks_system_light_without_thread_locals() {
    let auto_dark =
        ThemeSpec::from_palette_id("pocket-neutral", ThemeLook::Pocket, ThemeMode::Auto, false);
    let auto_light =
        ThemeSpec::from_palette_id("pocket-neutral", ThemeLook::Pocket, ThemeMode::Auto, true);
    let forced_dark =
        ThemeSpec::from_palette_id("pocket-neutral", ThemeLook::Pocket, ThemeMode::Dark, true);
    let forced_light =
        ThemeSpec::from_palette_id("pocket-neutral", ThemeLook::Pocket, ThemeMode::Light, false);

    assert!(!resolve_tokens(&auto_dark).is_light);
    assert!(resolve_tokens(&auto_light).is_light);
    assert!(!resolve_tokens(&forced_dark).is_light);
    assert!(resolve_tokens(&forced_light).is_light);
}

#[test]
fn palette_css_overrides_and_json_roundtrip() {
    let mut spec = PaletteSpec::tokyo_night();
    assert_eq!(spec.fg_light, 0xb4bee6);
    assert_eq!(PaletteSpec::pocket_neutral().fg_light, 0xe8ecf4);
    assert_eq!(PaletteSpec::lantern().fg_light, 0xe2d9cb);
    let applied = spec.apply_css_tokens([
        ("--o-bg", "#112233"),
        ("--o-fg-light", "#ccddee"),
        ("--o-accent", "#3366ff"),
        ("--o-red", "rgb(220, 40, 60)"),
        ("--unknown", "#ffffff"),
    ]);
    assert_eq!(
        applied,
        vec!["--o-bg", "--o-fg-light", "--o-accent", "--o-red"]
    );
    assert_eq!(spec.bg, 0x112233);
    assert_eq!(spec.fg_light, 0xccddee);
    assert_eq!(spec.accent, 0x3366ff);
    assert_eq!(spec.red, 0xdc283c);
    assert_eq!(spec.accent_hue, AccentHue::Palette);
    let exported = spec.to_css_tokens();
    assert_eq!(
        exported.get("--o-fg-light").map(String::as_str),
        Some("#ccddee")
    );
    assert_eq!(exported.len(), 17);

    let json = serde_json::to_string(&spec).expect("serialize PaletteSpec");
    let roundtrip: PaletteSpec = serde_json::from_str(&json).expect("deserialize PaletteSpec");
    assert_eq!(roundtrip, spec);
}

#[test]
fn split_memo_keys_isolate_reading_changes_from_chrome() {
    let resolved = resolve_theme(&ThemeSpec::pocket_dark());
    let r1 = resolved.reading_key(15.0, ColumnWidth::Comfortable);
    let r2 = resolved.reading_key(18.5, ColumnWidth::Wide);

    assert_eq!(r1.chrome, r2.chrome);
    assert_ne!(r1, r2);

    let compact = resolve_theme(&ThemeSpec::pocket_dark().with_density(Density::Compact));
    assert_ne!(resolved.chrome_key, compact.chrome_key);
    assert_ne!(resolved.content_hash, compact.content_hash);
}

fn synthetic_adversarial_palettes() -> Vec<(&'static str, PaletteSpec)> {
    vec![
        (
            "pure-black",
            PaletteSpec {
                bg: 0x000000,
                bg_dark: 0x000000,
                bg_darker: 0x000000,
                bg_light: 0x111111,
                fg: 0xffffff,
                fg_dim: 0x333333,
                fg_light: 0xeeeeee,
                fg_bright: 0xffffff,
                accent: 0xffff00,
                brand: 0x00ffff,
                selection: 0x222222,
                red: 0x880000,
                yellow: 0x444400,
                green: 0x004400,
                cyan: 0x003344,
                blue: 0x000066,
                magenta: 0x440044,
                is_light: false,
                accent_hue: AccentHue::Palette,
            },
        ),
        (
            "pure-white",
            PaletteSpec {
                bg: 0xffffff,
                bg_dark: 0xf0f0f0,
                bg_darker: 0xe0e0e0,
                bg_light: 0xffffff,
                fg: 0x000000,
                fg_dim: 0xcccccc,
                fg_light: 0x111111,
                fg_bright: 0x000000,
                accent: 0xffff00,
                brand: 0x00ffff,
                selection: 0xeeeeee,
                red: 0xffaaaa,
                yellow: 0xffff88,
                green: 0xaaffaa,
                cyan: 0xaaffff,
                blue: 0xaaaaff,
                magenta: 0xffaaff,
                is_light: true,
                accent_hue: AccentHue::Palette,
            },
        ),
        (
            "low-contrast-grey-on-grey",
            PaletteSpec {
                bg: 0x555555,
                bg_dark: 0x4d4d4d,
                bg_darker: 0x444444,
                bg_light: 0x5e5e5e,
                fg: 0x606060,
                fg_dim: 0x595959,
                fg_light: 0x636363,
                fg_bright: 0x666666,
                accent: 0x586068,
                brand: 0x685850,
                selection: 0x5a5a5a,
                red: 0x685252,
                yellow: 0x686452,
                green: 0x526852,
                cyan: 0x526468,
                blue: 0x525868,
                magenta: 0x645268,
                is_light: false,
                accent_hue: AccentHue::Palette,
            },
        ),
    ]
}

#[test]
fn wcag_aa_contrast_matrix_holds_for_all_builtin_and_adversarial_palettes() {
    let mut cases: Vec<(&str, PaletteSpec)> = vec![
        ("pocket-neutral", PaletteSpec::pocket_neutral()),
        ("pocket-neutral-light", PaletteSpec::pocket_neutral_light()),
        ("tokyo-night", PaletteSpec::tokyo_night()),
        ("lantern", PaletteSpec::lantern()),
        ("catppuccin", PaletteSpec::catppuccin()),
        ("catppuccin-latte", PaletteSpec::catppuccin_latte()),
        ("gruvbox", PaletteSpec::gruvbox()),
        ("nord", PaletteSpec::nord()),
        ("flexoki-light", PaletteSpec::flexoki_light()),
        ("rose-pine", PaletteSpec::rose_pine()),
        ("vantablack", PaletteSpec::vantablack()),
        ("white", PaletteSpec::white()),
    ];
    cases.extend(synthetic_adversarial_palettes());

    for (name, palette) in cases {
        for look in ThemeLook::ALL {
            let spec = ThemeSpec {
                palette,
                look: *look,
                mode: if palette.is_light {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                },
                system_is_light: palette.is_light,
                density: Density::Comfortable,
                motion_pref: MotionPref::Auto,
                system_reduced_motion: false,
                tiled: true,
                stamp: name.to_string(),
            };
            let t = resolve_tokens(&spec);
            let ctx = format!("{name}/{look:?}");

            // 1. Primary text roles >= 4.5:1 on all content planes
            for (plane_name, plane) in [
                ("pane", t.surface.pane),
                ("panel", t.surface.panel),
                ("card", t.surface.card),
                ("card_2", t.surface.card_2),
                ("sheet", t.surface.sheet),
            ] {
                for (ink_name, ink) in [
                    ("text", t.ink.text),
                    ("body", t.ink.body),
                    ("muted", t.ink.muted),
                ] {
                    let cr = contrast_over(ink, plane);
                    assert!(
                        cr >= WCAG_AA_TEXT - 0.01,
                        "{ctx}: {ink_name} on {plane_name} contrast {cr:.2} < 4.5"
                    );
                }
            }

            // 2. Filled button / CTA ink >= 4.5:1 across rest, hover, pressed
            for (fill_name, fill) in [
                ("accent.fill", t.accent.fill),
                ("accent.fill_hover", t.accent.fill_hover),
                ("accent.fill_pressed", t.accent.fill_pressed),
            ] {
                let cr = contrast_ratio(t.accent.ink, fill);
                assert!(
                    cr >= WCAG_AA_TEXT - 0.01,
                    "{ctx}: accent.ink on {fill_name} contrast {cr:.2} < 4.5"
                );
            }

            // 3. Status & link text colors >= 4.5:1 on pane and card
            for (plane_name, plane) in [("pane", t.surface.pane), ("card", t.surface.card)] {
                for (tok_name, tok) in [
                    ("ok", t.status.ok),
                    ("warn", t.status.warn),
                    ("err", t.status.err),
                    ("link", t.accent.link),
                    ("accent", t.accent.accent),
                    ("brand", t.accent.brand),
                    ("spark", t.accent.spark),
                ] {
                    let cr = contrast_over(tok, plane);
                    assert!(
                        cr >= WCAG_AA_TEXT - 0.01,
                        "{ctx}: {tok_name} on {plane_name} contrast {cr:.2} < 4.5"
                    );
                }

                // 4. Non-text UI graphics & focus ring >= 3.0:1 (WCAG 1.4.11)
                for (ui_name, ui_col) in [
                    ("focus_ring", t.accent.focus_ring),
                    ("glyph", t.ink.glyph),
                    ("control_ui", t.border.control_ui),
                ] {
                    let cr = contrast_over(ui_col, plane);
                    assert!(
                        cr >= WCAG_AA_UI - 0.01,
                        "{ctx}: {ui_name} on {plane_name} contrast {cr:.2} < 3.0"
                    );
                }
            }

            // 5. Ordinary syntax text tokens >= 4.5:1 (WCAG AA text) on code_bg, pane, and card.
            for (plane_name, plane) in [
                ("code_bg", t.surface.code_bg),
                ("pane", t.surface.pane),
                ("card", t.surface.card),
            ] {
                for (hl_name, hl) in [
                    ("kw", t.syntax.kw),
                    ("str", t.syntax.str_),
                    ("num", t.syntax.num),
                    ("fn", t.syntax.fn_),
                    ("ty", t.syntax.ty),
                    ("op", t.syntax.op),
                    ("tag", t.syntax.tag),
                ] {
                    let cr = contrast_over(hl, plane);
                    assert!(
                        cr >= WCAG_AA_TEXT - 0.01,
                        "{ctx}: syntax.{hl_name} on {plane_name} contrast {cr:.2} < 4.5"
                    );
                }
            }

            // 6. ink_on helper guarantees >= 4.5:1 on arbitrary fills
            for fill in [t.accent.fill, t.status.ok, t.status.warn, t.status.err] {
                let ink = t.ink_on(fill);
                assert!(
                    contrast_ratio(ink, composite_over(fill, t.surface.pane))
                        >= WCAG_AA_TEXT - 0.01
                );
            }
        }
    }
}

#[test]
fn contrasting_ink_and_resolve_primary_hold_aa_on_mid_greys_including_777777() {
    // Regression: `#777777` previously failed against `#0c0e12` fallback (4.313 < 4.5).
    // Pure black/white fallback guarantees >= sqrt(21) (~4.58:1) across every opaque grey.
    let dim_dark = color_u32(0x14161b);
    let dim_light = color_u32(0xdce1ea);

    let grey_777 = color_u32(0x777777);
    let ink_777 = contrasting_ink(grey_777, dim_dark, dim_light);
    assert_eq!(ink_777, Color::BLACK);
    assert!(
        contrast_ratio(ink_777, grey_777) >= WCAG_AA_TEXT,
        "expected >= 4.5:1 on #777777, got {:.3}",
        contrast_ratio(ink_777, grey_777)
    );

    for v in 0u32..=255 {
        let hex = (v << 16) | (v << 8) | v;
        let surface = color_u32(hex);
        let chosen = contrasting_ink(surface, dim_dark, dim_light);
        let cr = contrast_ratio(chosen, surface);
        assert!(
            cr >= WCAG_AA_TEXT,
            "contrasting_ink failed AA on #{hex:06x}: cr={cr:.3}"
        );
    }

    // Resolve primary CTA fills with `#777777` and nearby mid-greys across both looks and modes.
    for hex in [0x757575, 0x767676, 0x777777, 0x787878, 0x797979] {
        for (is_light, look) in [
            (false, ThemeLook::Lantern),
            (true, ThemeLook::Lantern),
            (false, ThemeLook::Pocket),
            (true, ThemeLook::Pocket),
        ] {
            let mut palette = if is_light {
                PaletteSpec::pocket_neutral_light()
            } else {
                PaletteSpec::lantern()
            };
            palette.accent = hex;
            palette.brand = hex;
            palette.accent_hue = AccentHue::Palette;

            let spec = ThemeSpec {
                palette,
                look,
                mode: if is_light {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                },
                system_is_light: is_light,
                density: Density::Comfortable,
                motion_pref: MotionPref::Auto,
                system_reduced_motion: false,
                tiled: true,
                stamp: format!("midgrey-{hex:06x}"),
            };
            let t = resolve_tokens(&spec);
            for (state, fill) in [
                ("fill", t.accent.fill),
                ("fill_hover", t.accent.fill_hover),
                ("fill_pressed", t.accent.fill_pressed),
            ] {
                let cr = contrast_ratio(t.accent.ink, fill);
                assert!(
                    cr >= WCAG_AA_TEXT - 0.01,
                    "accent #{hex:06x} ({look:?}, light={is_light}): accent.ink on {state} failed AA (cr={cr:.3})"
                );
            }
            let brand_cr = contrast_ratio(t.accent.brand_ink, t.accent.brand);
            assert!(
                brand_cr >= WCAG_AA_TEXT - 0.01,
                "brand #{hex:06x} ({look:?}, light={is_light}): brand_ink failed AA (cr={brand_cr:.3})"
            );
        }
    }
}

#[test]
fn thread_safe_parallel_theme_resolution_has_no_shared_mutable_state() {
    let handles: Vec<_> = (0..6)
        .map(|i| {
            std::thread::spawn(move || {
                let spec = match i % 3 {
                    0 => ThemeSpec::pocket_dark(),
                    1 => ThemeSpec::pocket_light(),
                    _ => ThemeSpec::lantern(),
                };
                let resolved = resolve_theme(&spec);
                (i % 3, resolved.tokens.is_light, resolved.tokens.look)
            })
        })
        .collect();

    for h in handles {
        let (kind, is_light, look) = h.join().expect("thread join");
        match kind {
            0 => assert!(!is_light && look == ThemeLook::Pocket),
            1 => assert!(is_light && look == ThemeLook::Pocket),
            _ => assert!(!is_light && look == ThemeLook::Lantern),
        }
    }
}

#[test]
fn scroll_bar_thumb_uses_rune_active_blend_space_across_looks() {
    use pp_design::{
        scroll_bar_style, scroll_bar_style_on, scroll_bar_thumb, scroll_bar_thumb_for_blend,
        scroll_bar_thumb_on,
    };
    use rune_kit::ScrollBarStyle;

    for (name, spec) in [
        ("pocket-dark", ThemeSpec::pocket_dark()),
        ("pocket-light", ThemeSpec::pocket_light()),
        ("lantern", ThemeSpec::lantern()),
    ] {
        let t = resolve_tokens(&spec);
        assert!(
            t.border.hair_2.a > 0.0 && t.border.hair_2.a < 0.99,
            "{name}: border.hair_2 must remain a translucent hairline token (a={})",
            t.border.hair_2.a
        );

        let flattened_pane = composite_over(t.border.hair_2, t.surface.pane);
        assert!(
            (flattened_pane.a - 1.0).abs() < 1e-4,
            "{name}: composite_over produces opaque color"
        );

        // sRGB blending: Rune keeps authored translucent sRGB hairline untouched.
        rune::theme::with_blend(true, || {
            let thumb = scroll_bar_thumb(&t);
            assert_eq!(thumb, t.border.hair_2, "{name}: sRGB thumb must be hair_2");
            assert_eq!(
                thumb,
                scroll_bar_thumb_for_blend(&t, t.surface.pane, true),
                "{name}: pure sRGB helper must match active blend helper"
            );
            assert_eq!(
                scroll_bar_thumb_on(&t, t.surface.panel),
                t.border.hair_2,
                "{name}: sRGB panel thumb must stay translucent hair_2"
            );
            assert_ne!(
                thumb, flattened_pane,
                "{name}: scroll thumb must not pre-flatten to opaque composite_over"
            );
            let expected_style = ScrollBarStyle::native(t.border.hair_2, t.ink.muted)
                .webkit_parts(8.0, 2.0, 4.0)
                .inside()
                .always_visible();
            assert_eq!(scroll_bar_style(&t), expected_style);
        });

        // Linear-light blending: Rune re-solves alpha for the backdrop via srgb_equivalent.
        rune::theme::with_blend(false, || {
            let expected_pane = rune::theme::srgb_equivalent(t.border.hair_2, t.surface.pane);
            let expected_panel = rune::theme::srgb_equivalent(t.border.hair_2, t.surface.panel);

            let thumb = scroll_bar_thumb(&t);
            assert_eq!(
                thumb, expected_pane,
                "{name}: linear thumb must match srgb_equivalent"
            );
            assert_eq!(
                thumb,
                scroll_bar_thumb_for_blend(&t, t.surface.pane, false),
                "{name}: pure linear helper must match active blend helper"
            );
            assert!(
                thumb.a < 0.99,
                "{name}: linear-compensated thumb must remain translucent (a={})",
                thumb.a
            );
            assert!(
                (thumb.a - t.border.hair_2.a).abs() > 1e-4,
                "{name}: linear-light blend must compensate alpha relative to sRGB hair_2 (linear={}, srgb={})",
                thumb.a,
                t.border.hair_2.a
            );
            assert_eq!(
                scroll_bar_style(&t),
                ScrollBarStyle::native(expected_pane, t.ink.muted)
                    .webkit_parts(8.0, 2.0, 4.0)
                    .inside()
                    .always_visible()
            );
            assert_eq!(
                scroll_bar_thumb_on(&t, t.surface.panel),
                expected_panel,
                "{name}: panel backdrop linear thumb must match srgb_equivalent(hair_2, panel)"
            );
            assert_eq!(
                scroll_bar_style_on(&t, t.surface.panel),
                ScrollBarStyle::native(expected_panel, t.ink.muted)
                    .webkit_parts(8.0, 2.0, 4.0)
                    .inside()
                    .always_visible()
            );
        });
    }
}

#[test]
fn badge_link_tone_meets_wcag_aa_across_themes_densities_surfaces_and_blend_modes() {
    // Verify linear-light vs sRGB compositing diverge as expected on bright translucent fg over
    // dark bg (Lantern regression guard: linear composition of uncompensated 14% wash is lighter).
    let lantern_t = resolve_tokens(&ThemeSpec::lantern());
    let raw_wash = lantern_t.accent.link.alpha(0.14);
    let raw_srgb_raised = composite_over(raw_wash, lantern_t.surface.raised);
    let raw_lin_raised = composite_over_linear(raw_wash, lantern_t.surface.raised);
    assert!(
        pp_design::tokens::relative_luminance(raw_lin_raised)
            > pp_design::tokens::relative_luminance(raw_srgb_raised),
        "linear-light compositing of bright wash over dark raised surface must be lighter than sRGB"
    );

    // 1. Primary themes × all 3 densities × both blend modes (sRGB & linear-light) × all 7 surfaces
    //    × soft and solid variants.
    let primary_themes = [
        ("pocket-dark", ThemeSpec::pocket_dark()),
        ("pocket-light", ThemeSpec::pocket_light()),
        ("lantern", ThemeSpec::lantern()),
    ];

    for (theme_name, base_spec) in &primary_themes {
        for &density in Density::ALL {
            let t = resolve_tokens(&base_spec.clone().with_density(density));
            let planes = [
                ("pane", t.surface.pane),
                ("panel", t.surface.panel),
                ("card", t.surface.card),
                ("card_2", t.surface.card_2),
                ("sheet", t.surface.sheet),
                ("code_bg", t.surface.code_bg),
                ("raised", t.surface.raised),
            ];

            for blends_srgb in [true, false] {
                let mode_name = if blends_srgb { "srgb" } else { "linear" };
                let ctx = format!("{theme_name}/{density:?}/{mode_name}");

                let (soft_fill, soft_ink, soft_border) =
                    BadgeTone::Link.badge_colors_for_blend(&t, false, blends_srgb);
                let active_soft = rune::theme::with_blend(blends_srgb, || {
                    BadgeTone::Link.badge_colors(&t, false)
                });
                assert_eq!(
                    active_soft,
                    (soft_fill, soft_ink, soft_border),
                    "{ctx}: active-blend badge_colors must match badge_colors_for_blend"
                );
                assert!(
                    (soft_ink.a - 1.0).abs() < 1e-4,
                    "{ctx}: soft link ink must be opaque, got a={}",
                    soft_ink.a
                );

                if blends_srgb {
                    assert!(
                        soft_fill.a > 0.0 && soft_fill.a <= 0.20,
                        "{ctx}: sRGB soft link badge fill should be subtle translucent tint, got a={}",
                        soft_fill.a
                    );
                    assert!(
                        soft_border.a > 0.0 && soft_border.a <= 0.60,
                        "{ctx}: sRGB soft link badge border should be subtle hairline, got a={}",
                        soft_border.a
                    );
                } else {
                    let expected_fill =
                        rune::theme::srgb_equivalent(t.accent.link.alpha(0.14), t.surface.pane);
                    let expected_border =
                        rune::theme::srgb_equivalent(t.accent.link.alpha(0.42), t.surface.pane);
                    assert_eq!(
                        soft_fill, expected_fill,
                        "{ctx}: linear soft link fill must match srgb_equivalent"
                    );
                    assert_eq!(
                        soft_border, expected_border,
                        "{ctx}: linear soft link border must match srgb_equivalent"
                    );
                    assert!(
                        soft_fill.a > 0.0 && soft_fill.a < 0.99,
                        "{ctx}: linear soft link fill must stay translucent, got a={}",
                        soft_fill.a
                    );
                    assert!(
                        (soft_fill.a - 0.14).abs() > 1e-3,
                        "{ctx}: linear soft link fill must compensate alpha relative to sRGB 0.14 (got {})",
                        soft_fill.a
                    );
                }

                for (plane_name, plane) in planes {
                    let eff_bg = composite_over_for_blend(soft_fill, plane, blends_srgb);
                    let cr = contrast_over_for_blend(soft_ink, eff_bg, blends_srgb);
                    assert!(
                        cr >= WCAG_AA_TEXT,
                        "{ctx}: soft BadgeTone::Link on {plane_name} failed WCAG AA ({cr:.3} < {WCAG_AA_TEXT})"
                    );
                }

                // Solid link badge: opaque accent.link fill with >= 4.5:1 ink_on foreground in
                // both blend spaces across every surface.
                let (solid_fill, solid_ink, solid_border) =
                    BadgeTone::Link.badge_colors_for_blend(&t, true, blends_srgb);
                let active_solid =
                    rune::theme::with_blend(blends_srgb, || BadgeTone::Link.badge_colors(&t, true));
                assert_eq!(
                    active_solid,
                    (solid_fill, solid_ink, solid_border),
                    "{ctx}: active-blend solid badge_colors must match badge_colors_for_blend"
                );
                assert_eq!(
                    solid_fill, t.accent.link,
                    "{ctx}: solid fill must be accent.link"
                );
                assert_eq!(solid_border, Color::TRANSPARENT);
                for (plane_name, plane) in planes {
                    let eff_bg = composite_over_for_blend(solid_fill, plane, blends_srgb);
                    let solid_cr = contrast_over_for_blend(solid_ink, eff_bg, blends_srgb);
                    assert!(
                        solid_cr >= WCAG_AA_TEXT,
                        "{ctx}: solid BadgeTone::Link on {plane_name} failed WCAG AA ({solid_cr:.3} < {WCAG_AA_TEXT})"
                    );
                }

                // In Pocket neutral dark/light, link badge ink must remain distinct from coral Accent.
                if *theme_name == "pocket-dark" || *theme_name == "pocket-light" {
                    let (_, accent_ink, _) = BadgeTone::Accent.badge_colors(&t, false);
                    assert!(
                        delta_e_oklab(soft_ink, accent_ink) > 0.15,
                        "{ctx}: BadgeTone::Link ink must stay clearly distinct from coral BadgeTone::Accent"
                    );
                }
            }
        }
    }

    // 2. Exhaustive matrix across all 12 built-in + 3 adversarial palettes × both looks
    //    × all 3 densities × both blend modes (sRGB & linear) × all 7 surfaces × soft & solid.
    let mut palettes: Vec<(&str, PaletteSpec)> = vec![
        ("pocket-neutral", PaletteSpec::pocket_neutral()),
        ("pocket-neutral-light", PaletteSpec::pocket_neutral_light()),
        ("tokyo-night", PaletteSpec::tokyo_night()),
        ("lantern", PaletteSpec::lantern()),
        ("catppuccin", PaletteSpec::catppuccin()),
        ("catppuccin-latte", PaletteSpec::catppuccin_latte()),
        ("gruvbox", PaletteSpec::gruvbox()),
        ("nord", PaletteSpec::nord()),
        ("flexoki-light", PaletteSpec::flexoki_light()),
        ("rose-pine", PaletteSpec::rose_pine()),
        ("vantablack", PaletteSpec::vantablack()),
        ("white", PaletteSpec::white()),
    ];
    palettes.extend(synthetic_adversarial_palettes());

    for (name, palette) in palettes {
        for &look in ThemeLook::ALL {
            for &density in Density::ALL {
                let t = resolve_tokens(&ThemeSpec {
                    palette,
                    look,
                    mode: if palette.is_light {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    },
                    system_is_light: palette.is_light,
                    density,
                    motion_pref: MotionPref::Auto,
                    system_reduced_motion: false,
                    tiled: true,
                    stamp: name.to_string(),
                });
                let planes = [
                    ("pane", t.surface.pane),
                    ("panel", t.surface.panel),
                    ("card", t.surface.card),
                    ("card_2", t.surface.card_2),
                    ("sheet", t.surface.sheet),
                    ("code_bg", t.surface.code_bg),
                    ("raised", t.surface.raised),
                ];

                for blends_srgb in [true, false] {
                    let mode_name = if blends_srgb { "srgb" } else { "linear" };
                    let ctx = format!("{name}/{look:?}/{density:?}/{mode_name}");

                    let (soft_fill, soft_ink, _) =
                        BadgeTone::Link.badge_colors_for_blend(&t, false, blends_srgb);
                    for (plane_name, plane) in planes {
                        let eff_bg = composite_over_for_blend(soft_fill, plane, blends_srgb);
                        let cr = contrast_over_for_blend(soft_ink, eff_bg, blends_srgb);
                        assert!(
                            cr >= WCAG_AA_TEXT,
                            "{ctx}: soft BadgeTone::Link on {plane_name} failed AA ({cr:.3} < {WCAG_AA_TEXT})"
                        );
                    }

                    let (solid_fill, solid_ink, _) =
                        BadgeTone::Link.badge_colors_for_blend(&t, true, blends_srgb);
                    for (plane_name, plane) in planes {
                        let eff_bg = composite_over_for_blend(solid_fill, plane, blends_srgb);
                        let solid_cr = contrast_over_for_blend(solid_ink, eff_bg, blends_srgb);
                        assert!(
                            solid_cr >= WCAG_AA_TEXT,
                            "{ctx}: solid BadgeTone::Link on {plane_name} failed AA ({solid_cr:.3} < {WCAG_AA_TEXT})"
                        );
                    }
                }
            }
        }
    }
}
