//! P-052: compare painted Fira Code glyphs, not advances (ligatures preserve cell widths).

use std::hash::{DefaultHasher, Hash, Hasher};

use rune::text::{FontConfig, TextSystem};
use rune::{Env, Family, Runtime, TextStyle, text};

const FONT: &[u8] = include_bytes!("../../../assets/fonts/FiraCode-VF.woff2");
const FAMILY: &str = "Fira Code";
const CODE: &str = "-> => != === !== <= >= <=> ::: && ||";
// Match theme_kit::follow_theme_fonts.
const ON: &str = "'calt' 1, 'liga' 1";
const OFF: &str = "'calt' 0, 'liga' 0, 'clig' 0, 'dlig' 0";

fn fingerprint(mono: bool, family_css: &str, span_css: Option<&'static str>) -> u64 {
    // A fresh atlas per case avoids hashing glyphs left over from a previous paint.
    let fonts = TextSystem::with_config(
        FontConfig::new()
            .fonts(&[FONT])
            .families(FAMILY, FAMILY)
            .system_fonts(false),
    );
    let family = if mono { Family::Mono } else { Family::Sans };
    assert_eq!(fonts.resolved_family(family).as_deref(), Some(FAMILY));
    let mut rt = Runtime::with_text(
        (mono, span_css),
        |&(mono, span), _| {
            let style = TextStyle::new(24.0, 400.0);
            let row = text(CODE).font(if mono { style.mono() } else { style });
            match span {
                Some(css) => row.span_features_css(0..CODE.len(), css),
                None => row,
            }
        },
        (900.0, 64.0),
        Env::new(true, 1.0),
        fonts,
    );
    rt.set_family_features(FAMILY, family_css);
    rt.frame(0.0);
    let buffers = rt.paint_buffers_mut();
    assert!(!buffers.instances.is_empty(), "no painted primitives");
    let mut hash = DefaultHasher::new();
    for instance in buffers.instances {
        instance.rect.map(f32::to_bits).hash(&mut hash);
        instance.uv.map(f32::to_bits).hash(&mut hash);
    }
    let mut ink = false;
    for page in 0..buffers.atlas.page_count() {
        let pixels = buffers.atlas.page_data(page).expect("glyph atlas page");
        ink |= pixels.iter().any(|&alpha| alpha != 0);
        pixels.hash(&mut hash);
    }
    assert!(ink, "no CPU glyph masks; cannot compare this paint path");
    rt.clear_family_features(FAMILY);
    hash.finish()
}

#[test]
fn fira_code_mono_ligature_probe() {
    // Same face through the sans role: a positive control for contextual substitutions.
    let control = [fingerprint(false, OFF, None), fingerprint(false, ON, None)];
    let family = [fingerprint(true, OFF, None), fingerprint(true, ON, None)];
    let span = [
        fingerprint(true, OFF, Some(OFF)),
        fingerprint(true, OFF, Some(ON)),
    ];
    eprintln!(
        "Fira Code off/on: control={control:016x?} mono-family={family:016x?} mono-span={span:016x?}; changed: control={} family={} span={}",
        control[0] != control[1],
        family[0] != family[1],
        span[0] != span[1],
    );
    assert_eq!(
        family[0],
        fingerprint(true, OFF, None),
        "unstable paint fingerprint"
    );
}
