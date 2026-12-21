//! Typography scale, font asset provenance, family stack, and ligature contract tests.

use std::path::Path;

use pp_design::tokens::{Density, SpacingScale, ThemeLook};
use pp_design::typography::{
    CODE_SCALE, CORE_FONT_ASSETS, CodeLigaturesPref, DEFAULT_FAMILIES, DEFAULT_MONO_STACK,
    DEFAULT_SANS_STACK, DEFAULT_TEXT_SIZE, FontConfig, MAX_TEXT_SIZE, MIN_TEXT_SIZE, MONO_PRIMARY,
    OPTIONAL_FONT_ASSETS, POCKET_CODE_SCALE, SANS_PRIMARY, TEXT_SIZE_STEP, TypeScale,
    all_font_bytes, build_family_stack, conversation_text_size, core_font_bytes,
    map_web_font_alias,
};

#[test]
fn bundled_fonts_have_valid_woff2_headers_and_license_files() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");

    assert_eq!(CORE_FONT_ASSETS.len(), 3);
    assert_eq!(OPTIONAL_FONT_ASSETS.len(), 7);
    assert_eq!(core_font_bytes().len(), 3);
    assert_eq!(all_font_bytes().len(), 10);

    for asset in CORE_FONT_ASSETS.iter().chain(OPTIONAL_FONT_ASSETS.iter()) {
        assert!(
            asset.bytes.len() > 1024,
            "font asset {} unexpectedly small",
            asset.id
        );
        assert_eq!(
            &asset.bytes[0..4],
            b"wOF2",
            "font asset {} must be valid WOFF2",
            asset.id
        );
        assert!(asset.weight_min >= 100 && asset.weight_min <= asset.weight_max);
        assert!(asset.weight_max <= 900);
        // Every shipped font must carry SIL OFL 1.1 with an `*-OFL.txt` notice file collected by `scripts/notices.sh`.
        assert_eq!(
            asset.license, "SIL Open Font License 1.1",
            "font asset {} must have resolved SIL OFL 1.1 license",
            asset.id
        );
        assert!(
            asset.license_file.ends_with("-OFL.txt"),
            "license file {} for {} must match scripts/notices.sh *-OFL.txt convention",
            asset.license_file,
            asset.id
        );
        let lic = repo_root.join(asset.license_file);
        assert!(
            lic.is_file(),
            "missing license file {} for {}",
            lic.display(),
            asset.id
        );
    }

    // Ensure unresolved NerdFontsSymbolsMono binary and notices are not present in assets/fonts.
    assert!(
        !repo_root
            .join("assets/fonts/NerdFontsSymbolsMono.woff2")
            .exists()
    );
    assert!(
        !repo_root
            .join("assets/fonts/NerdFonts-LICENSE.txt")
            .exists()
    );
    assert!(!repo_root.join("assets/fonts/NerdFonts-README.txt").exists());
}

#[test]
fn default_family_stacks_and_web_aliases_match_web_style_css() {
    assert_eq!(DEFAULT_FAMILIES, (DEFAULT_SANS_STACK, DEFAULT_MONO_STACK));
    assert!(DEFAULT_SANS_STACK.starts_with(SANS_PRIMARY));
    assert!(DEFAULT_MONO_STACK.starts_with(MONO_PRIMARY));
    assert!(!DEFAULT_MONO_STACK.contains("Nerd"));

    assert_eq!(map_web_font_alias("Pocket Sans"), Some("Geist"));
    assert_eq!(map_web_font_alias("Pocket Mono"), Some("JetBrains Mono"));
    assert_eq!(map_web_font_alias("Pocket Nerd Symbols"), None);
    assert_eq!(map_web_font_alias("Pocket Fira Code"), Some("Fira Code"));
    assert_eq!(map_web_font_alias("Pocket Iosevka"), Some("Iosevka"));
    assert_eq!(map_web_font_alias("Pocket Inter"), Some("Inter"));
    assert_eq!(
        map_web_font_alias("Pocket IBM Plex Mono"),
        Some("IBM Plex Mono")
    );

    // Preserve default stack without duplication when theme selects Pocket Sans / Pocket Mono
    assert_eq!(
        build_family_stack(Some("Pocket Sans"), DEFAULT_SANS_STACK),
        DEFAULT_SANS_STACK
    );
    assert_eq!(
        build_family_stack(Some("Pocket Mono"), DEFAULT_MONO_STACK),
        DEFAULT_MONO_STACK
    );
    assert_eq!(
        build_family_stack(None, DEFAULT_SANS_STACK),
        DEFAULT_SANS_STACK
    );
    assert_eq!(
        build_family_stack(Some("   "), DEFAULT_MONO_STACK),
        DEFAULT_MONO_STACK
    );
    assert_eq!(
        build_family_stack(Some("Pocket Fira Code"), DEFAULT_MONO_STACK),
        format!("Fira Code, {DEFAULT_MONO_STACK}")
    );
    // Sanitize quotes / semicolons / control chars and map comma-separated web CSS stacks
    assert_eq!(
        build_family_stack(Some("\"Custom;Font\"\n"), DEFAULT_SANS_STACK),
        format!("CustomFont, {DEFAULT_SANS_STACK}")
    );
    assert_eq!(
        build_family_stack(Some("\";\\\n"), DEFAULT_SANS_STACK),
        DEFAULT_SANS_STACK
    );
    // Honor explicit requested order even for families also in the fallback stack, deduplicating
    // fallback entries that already appeared in the explicit list.
    assert_eq!(
        build_family_stack(
            Some("\"Pocket Fira Code\", \"Pocket IBM Plex Mono\", monospace"),
            DEFAULT_MONO_STACK
        ),
        "Fira Code, IBM Plex Mono, monospace, JetBrains Mono, ui-monospace"
    );
}

#[test]
fn explicit_font_overrides_take_priority_ahead_of_fallback_stack() {
    // Selecting a font that also exists later in the fallback stack promotes it ahead of primary.
    assert_eq!(
        build_family_stack(Some("Pocket Inter"), DEFAULT_SANS_STACK),
        "Inter, Geist, ui-sans-serif, system-ui, sans-serif"
    );
    assert_eq!(
        build_family_stack(Some("Inter"), DEFAULT_SANS_STACK),
        "Inter, Geist, ui-sans-serif, system-ui, sans-serif"
    );
    assert_eq!(
        build_family_stack(Some("Pocket IBM Plex Mono"), DEFAULT_MONO_STACK),
        "IBM Plex Mono, JetBrains Mono, ui-monospace, monospace"
    );
    assert_eq!(
        build_family_stack(Some("IBM Plex Mono"), DEFAULT_MONO_STACK),
        "IBM Plex Mono, JetBrains Mono, ui-monospace, monospace"
    );

    // Mixed positions/order with arbitrary allowed families, aliases, and fallback entries.
    assert_eq!(
        build_family_stack(
            Some("Pocket Inter, \"Custom Sans\", Pocket Sans"),
            DEFAULT_SANS_STACK
        ),
        "Inter, Custom Sans, Geist, ui-sans-serif, system-ui, sans-serif"
    );
    assert_eq!(
        build_family_stack(
            Some("Pocket IBM Plex Mono, Pocket Iosevka, Pocket Mono"),
            DEFAULT_MONO_STACK
        ),
        "IBM Plex Mono, Iosevka, JetBrains Mono, ui-monospace, monospace"
    );

    // Deduplicate duplicates within the explicit list (exact, aliased, and case-insensitive).
    assert_eq!(
        build_family_stack(
            Some("SF Pro, Pocket Inter, Inter, inter, Geist, Pocket Sans"),
            DEFAULT_SANS_STACK
        ),
        "SF Pro, Inter, Geist, ui-sans-serif, system-ui, sans-serif"
    );
    assert_eq!(
        build_family_stack(
            Some("Fira Code, Pocket Fira Code, fira code, Pocket IBM Plex Mono, ibm plex mono"),
            DEFAULT_MONO_STACK
        ),
        "Fira Code, IBM Plex Mono, JetBrains Mono, ui-monospace, monospace"
    );

    // Sanitized comma-separated input with quotes, semicolons, backslashes, control chars, blanks.
    assert_eq!(
        build_family_stack(
            Some(" , \"Custom;Font\"\n, 'Pocket Inter';, \\\"Geist\\\" "),
            DEFAULT_SANS_STACK
        ),
        "CustomFont, Inter, Geist, ui-sans-serif, system-ui, sans-serif"
    );

    // End-to-end FontConfig::resolve keeps explicit Pocket Inter / Pocket IBM Plex Mono first.
    let cfg = FontConfig::resolve(
        Some("Pocket Inter"),
        Some("Pocket IBM Plex Mono"),
        CodeLigaturesPref::Theme,
        false,
    );
    assert_eq!(
        cfg.sans,
        "Inter, Geist, ui-sans-serif, system-ui, sans-serif"
    );
    assert_eq!(
        cfg.mono,
        "IBM Plex Mono, JetBrains Mono, ui-monospace, monospace"
    );
    let named: Vec<&str> = cfg.named_families().collect();
    assert_eq!(
        named,
        vec!["Inter", "Geist", "IBM Plex Mono", "JetBrains Mono"]
    );
}

#[test]
fn font_config_resolves_ligatures_and_named_families() {
    let cfg_off = FontConfig::resolve(None, None, CodeLigaturesPref::Theme, false);
    assert!(!cfg_off.ligatures);
    assert_eq!(
        cfg_off.feature_settings(),
        "'calt' 0, 'liga' 0, 'clig' 0, 'dlig' 0"
    );

    let cfg_on = FontConfig::resolve(
        Some("Pocket Inter"),
        Some("Pocket Fira Code"),
        CodeLigaturesPref::On,
        false,
    );
    assert!(cfg_on.ligatures);
    assert_eq!(cfg_on.feature_settings(), "'calt' 1, 'liga' 1");
    let named: Vec<&str> = cfg_on.named_families().collect();
    assert_eq!(
        named,
        vec![
            "Inter",
            "Geist",
            "Fira Code",
            "JetBrains Mono",
            "IBM Plex Mono"
        ]
    );
    assert!(!named.iter().any(|f| f.contains("Nerd")));
    assert!(!named.contains(&"sans-serif"));
    assert!(!named.contains(&"monospace"));

    let cfg_forced_off = FontConfig::resolve(None, None, CodeLigaturesPref::Off, true);
    assert!(!cfg_forced_off.ligatures);
}

#[test]
fn type_scale_and_conversation_quantization_match_web_contract() {
    assert_eq!(MIN_TEXT_SIZE, 10.0);
    assert_eq!(MAX_TEXT_SIZE, 32.0);
    assert_eq!(TEXT_SIZE_STEP, 0.5);
    assert_eq!(DEFAULT_TEXT_SIZE, 15.0);

    assert_eq!(conversation_text_size(f32::NAN), 15.0);
    assert_eq!(conversation_text_size(f32::INFINITY), 15.0);
    assert_eq!(conversation_text_size(4.0), 10.0);
    assert_eq!(conversation_text_size(99.0), 32.0);
    assert_eq!(conversation_text_size(15.24), 15.0);
    assert_eq!(conversation_text_size(15.26), 15.5);

    let ty = TypeScale::chrome();
    assert_eq!(ty.display_for_width(699.0).size, 35.0);
    assert_eq!(ty.display_for_width(700.0).size, 48.0);

    let pocket_comfy = SpacingScale::for_look_and_density(ThemeLook::Pocket, Density::Comfortable);
    let pocket_tight = SpacingScale::for_look_and_density(ThemeLook::Pocket, Density::Tight);
    let lantern_comfy =
        SpacingScale::for_look_and_density(ThemeLook::Lantern, Density::Comfortable);

    let b_pocket = TypeScale::conversation_body(15.0, pocket_comfy);
    let b_tight = TypeScale::conversation_body(15.0, pocket_tight);
    let b_lantern = TypeScale::conversation_body(15.0, lantern_comfy);

    assert_eq!(b_pocket.size, 15.0);
    assert_eq!(b_pocket.line_height, (15.0_f32 * 1.56).round());
    assert!(b_tight.line_height < b_pocket.line_height);
    assert!(b_lantern.line_height > b_pocket.line_height);

    let code = TypeScale::conversation_code(18.0);
    assert!((code.size - 18.0 * CODE_SCALE).abs() < 0.001);
    assert_eq!(code.line_height, (18.0_f32 * 1.25).round());

    let code_pocket = TypeScale::conversation_code_for_look(15.0, ThemeLook::Pocket);
    let code_lantern = TypeScale::conversation_code_for_look(15.0, ThemeLook::Lantern);
    assert!((code_pocket.size - 15.0 * POCKET_CODE_SCALE).abs() < 0.001);
    assert!((code_lantern.size - 15.0 * CODE_SCALE).abs() < 0.001);
    assert!(code_pocket.size > code_lantern.size);
}
