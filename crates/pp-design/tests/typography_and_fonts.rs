//! Typography scale, font asset provenance, family stack, and ligature contract tests.

use std::path::Path;

use pp_design::tokens::{Density, SpacingScale, ThemeLook, ThemeSpec, resolve_theme};
use pp_design::typography::{
    CODE_SCALE, CORE_FONT_ASSETS, CodeLigaturesPref, DEFAULT_FAMILIES, DEFAULT_MONO_STACK,
    DEFAULT_SANS_STACK, DEFAULT_TEXT_SIZE, FontConfig, MAX_TEXT_SIZE, MIN_TEXT_SIZE, MONO_PRIMARY,
    OPTIONAL_FONT_ASSETS, POCKET_CODE_SCALE, SANS_PRIMARY, TEXT_SIZE_STEP, TypeScale,
    all_font_bytes, build_family_stack, conversation_text_size, core_font_bytes,
    map_web_font_alias,
};
use rune::{Cx, El, Env, Family, RendererKind, Runtime, col, el, row, text};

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

#[test]
fn sidebar_status_role_exact_metrics_and_working_fits_220pt_sidebar() {
    let ty = TypeScale::chrome();
    let status = ty.status;
    assert_eq!(status, TypeScale::sidebar_status());
    assert_eq!(status.size, 11.5);
    assert_eq!(status.line_height, 14.0);
    assert_eq!(status.weight, 500.0);
    assert_eq!(status.family, Family::Sans);
    assert!(!status.italic);

    // Existing TypeScale roles remain untouched.
    assert_eq!(
        (ty.title.size, ty.title.weight, ty.title.line_height),
        (17.0, 600.0, 24.0)
    );
    assert_eq!(
        (ty.section.size, ty.section.weight, ty.section.line_height),
        (14.0, 600.0, 20.0)
    );
    assert_eq!(
        (ty.ui.size, ty.ui.weight, ty.ui.line_height),
        (13.0, 440.0, 20.0)
    );
    assert_eq!(
        (
            ty.ui_medium.size,
            ty.ui_medium.weight,
            ty.ui_medium.line_height
        ),
        (13.0, 530.0, 20.0)
    );
    assert_eq!(
        (
            ty.ui_compact.size,
            ty.ui_compact.weight,
            ty.ui_compact.line_height
        ),
        (13.0, 440.0, 16.0)
    );
    assert_eq!(
        (ty.small.size, ty.small.weight, ty.small.line_height),
        (12.0, 440.0, 16.0)
    );
    assert_eq!(
        (
            ty.small_medium.size,
            ty.small_medium.weight,
            ty.small_medium.line_height
        ),
        (12.0, 520.0, 16.0)
    );
    assert_eq!(
        (
            ty.metadata.size,
            ty.metadata.weight,
            ty.metadata.line_height,
            ty.metadata.family
        ),
        (11.5, 440.0, 15.0, Family::Mono)
    );
    assert_eq!(
        (
            ty.keycap.size,
            ty.keycap.weight,
            ty.keycap.line_height,
            ty.keycap.family
        ),
        (11.0, 520.0, 14.0, Family::Mono)
    );
    assert_eq!(
        (ty.badge.size, ty.badge.weight, ty.badge.line_height),
        (10.0, 600.0, 12.0)
    );
    assert_eq!(
        (ty.display.size, ty.display.weight, ty.display.line_height),
        (48.0, 500.0, 54.0)
    );
    assert_eq!(
        (
            ty.display_compact.size,
            ty.display_compact.weight,
            ty.display_compact.line_height
        ),
        (35.0, 500.0, 40.0)
    );

    // Verify "Working" in TypeScale::sidebar_status() fits inside a 220 pt sidebar row alongside
    // the 48 pt minimum title width, 5 pt title gap, 16 pt status mark, 8 pt list/card insets, and
    // 24 pt trailing action target (desktop CB-01 budget: 99.19 pt line room -> 46.19 pt for status).
    struct SidebarProbe;
    fn view(_: &SidebarProbe, _: &mut Cx<SidebarProbe>) -> El {
        let resolved = resolve_theme(&ThemeSpec::pocket_dark());
        let t = resolved.tokens;
        let ty = TypeScale::chrome();
        let k = &resolved.kit;

        // Sidebar width 220 pt: list padding 8 pt/side -> list_w = 204 pt.
        // Card padding 8 pt/side (14 pt net with mark inset), 16 pt mark, 7 pt gaps, 24 pt right hit.
        let title_row = row()
            .key("sidebar-row-title-line")
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(5.0)
            .child(
                text("Long session title that truncates cleanly")
                    .key("sidebar-row-title")
                    .font(k.text(ty.ui_medium))
                    .color(t.ink.text)
                    .grow(1.0)
                    .shrink()
                    .min_w(48.0)
                    .truncate(),
            )
            .child(
                text("Working")
                    .key("sidebar-row-status")
                    .font(k.text(TypeScale::sidebar_status()))
                    .color(t.ink.muted),
            );

        let compare_small = text("Working")
            .key("sidebar-row-status-small-medium")
            .font(k.text(ty.small_medium))
            .color(t.ink.muted);

        col()
            .key("sidebar-root")
            .w(220.0)
            .h(96.0)
            .px(8.0)
            .py(6.0)
            .gap(6.0)
            .fill(t.surface.panel)
            .child(
                row()
                    .key("sidebar-card")
                    .w_full()
                    .px(7.0)
                    .py(6.0)
                    .gap(7.0)
                    .items_center()
                    .child(el().size(16.0, 16.0))
                    .child(col().grow(1.0).shrink().min_w(0.0).child(title_row))
                    .child(el().size(24.0, 24.0)),
            )
            .child(row().child(compare_small))
    }

    let mut rt = Runtime::new(SidebarProbe, view, (220.0, 96.0), Env::new(true, 1.0));
    rt.set_renderer_kind(RendererKind::Cpu);
    for bytes in core_font_bytes() {
        rt.add_static_font(bytes);
    }
    rt.set_font_families(DEFAULT_SANS_STACK, DEFAULT_MONO_STACK);
    rt.frame(0.0);

    let els = rt.elements();
    let find = |k: &str| {
        els.iter()
            .find(|e| e.key.as_deref() == Some(k))
            .unwrap_or_else(|| panic!("missing element {k}"))
    };
    let status_el = find("sidebar-row-status");
    let title_el = find("sidebar-row-title");
    let line_el = find("sidebar-row-title-line");
    let small_medium_el = find("sidebar-row-status-small-medium");

    assert!(
        status_el.rect[2] > 20.0 && status_el.rect[2] <= 46.19,
        "expected 'Working' at 11.5pt sans w500 to fit within 46.19pt CB-01 budget, got w={:.2}",
        status_el.rect[2]
    );
    assert!(
        status_el.rect[2] < small_medium_el.rect[2],
        "11.5pt status ({:.2}pt) must be narrower than 12pt small_medium ({:.2}pt)",
        status_el.rect[2],
        small_medium_el.rect[2]
    );
    assert!(
        title_el.rect[2] >= 48.0 - 0.5,
        "title must preserve >= 48pt minimum width beside 'Working' at 220pt sidebar, got {:.2}",
        title_el.rect[2]
    );
    assert!(
        status_el.rect[0] + status_el.rect[2] <= line_el.rect[0] + line_el.rect[2] + 0.5,
        "status label must not overflow title line: status={:?}, line={:?}",
        status_el.rect,
        line_el.rect
    );
    assert!(
        status_el.rect[0] + status_el.rect[2] <= 220.0 + 0.5,
        "status label must not overflow 220pt sidebar: {:?}",
        status_el.rect
    );
}
