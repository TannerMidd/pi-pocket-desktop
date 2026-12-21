//! Color math, OKLab/OKLCH derivation, alpha compositing, and WCAG 2.1 contrast calibration.

use rune::Color;

/// WCAG 2.1 AA minimum contrast ratio for normal body/UI text.
pub const WCAG_AA_TEXT: f32 = 4.5;

/// WCAG 2.1 AA minimum contrast ratio for large text, icons, focus rings, and UI borders.
pub const WCAG_AA_UI: f32 = 3.0;

/// Decodes a packed 24-bit sRGB `0xRRGGBB` integer into a linear-light [`rune::Color`].
#[inline]
pub fn color_u32(rgb: u32) -> Color {
    Color::srgb(rgb)
}

/// Decodes `0xRRGGBB` with an explicit alpha channel (`0.0..=1.0`).
#[inline]
pub fn color_u32_alpha(rgb: u32, alpha: f32) -> Color {
    Color::srgb(rgb).alpha(alpha.clamp(0.0, 1.0))
}

/// Converts a linear-light channel to sRGB `[0.0, 1.0]`.
#[inline]
fn linear_to_srgb_channel(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Converts an sRGB `[0.0, 1.0]` channel to linear-light.
#[inline]
fn srgb_to_linear_channel(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Encodes a [`rune::Color`] as an 8-bit sRGB `[r, g, b]` triple.
#[inline]
pub fn to_srgb_u8(c: Color) -> [u8; 3] {
    [
        (linear_to_srgb_channel(c.r) * 255.0).round() as u8,
        (linear_to_srgb_channel(c.g) * 255.0).round() as u8,
        (linear_to_srgb_channel(c.b) * 255.0).round() as u8,
    ]
}

/// Encodes a [`rune::Color`] as packed `0xRRGGBB`.
#[inline]
pub fn to_srgb_u32(c: Color) -> u32 {
    let [r, g, b] = to_srgb_u8(c);
    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

/// Euclidean distance in OKLab (`ΔE_OK`) between two colors.
#[inline]
pub fn delta_e_oklab(a: Color, b: Color) -> f32 {
    let la = a.to_oklab();
    let lb = b.to_oklab();
    let dl = la[0] - lb[0];
    let da = la[1] - lb[1];
    let db = la[2] - lb[2];
    (dl * dl + da * da + db * db).sqrt()
}

/// Perceptually interpolates `t` (`0.0..=1.0`) of the way from `a` to `b` in OKLab.
///
/// Mirrors CSS `color-mix(in oklab, b (t*100)%, a)`.
#[inline]
pub fn mix_oklab(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let la = a.to_oklab();
    let lb = b.to_oklab();
    Color::from_oklab([
        la[0] + (lb[0] - la[0]) * t,
        la[1] + (lb[1] - la[1]) * t,
        la[2] + (lb[2] - la[2]) * t,
        la[3] + (lb[3] - la[3]) * t,
    ])
}

/// Interpolates `t` (`0.0..=1.0`) of the way from `a` to `b` in gamma-encoded sRGB.
///
/// Mirrors CSS `color-mix(in srgb, b (t*100)%, a)`.
#[inline]
pub fn mix_srgb(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let ar = linear_to_srgb_channel(a.r);
    let ag = linear_to_srgb_channel(a.g);
    let ab = linear_to_srgb_channel(a.b);
    let br = linear_to_srgb_channel(b.r);
    let bg = linear_to_srgb_channel(b.g);
    let bb = linear_to_srgb_channel(b.b);
    Color {
        r: srgb_to_linear_channel(ar + (br - ar) * t),
        g: srgb_to_linear_channel(ag + (bg - ag) * t),
        b: srgb_to_linear_channel(ab + (bb - ab) * t),
        a: a.a + (b.a - a.a) * t,
    }
}

/// Derives an opaque color in OKLCH from `source`'s hue and chroma:
/// `oklch(from source l calc(c * c_scale) calc(h + hue_shift_deg))`.
///
/// When `c_abs` is `Some(c)`, uses `c` directly instead of scaling `source`'s chroma.
/// Out-of-gamut sRGB channels clip to `[0, 1]`, matching browser rendering.
#[inline]
pub fn oklch_from(
    source: Color,
    l: f32,
    c_scale: f32,
    c_abs: Option<f32>,
    hue_shift_deg: f32,
) -> Color {
    let [_, a, b, _] = source.to_oklab();
    let h = b.atan2(a) + hue_shift_deg.to_radians();
    let c = c_abs.unwrap_or_else(|| (a * a + b * b).sqrt() * c_scale);
    let raw = Color::from_oklab([l, c * h.cos(), c * h.sin(), 1.0]);
    Color {
        r: raw.r.clamp(0.0, 1.0),
        g: raw.g.clamp(0.0, 1.0),
        b: raw.b.clamp(0.0, 1.0),
        a: 1.0,
    }
}

/// Composites `fg` (potentially translucent) over an opaque `bg` using Porter-Duff source-over
/// in sRGB space (matching CSS compositing before WCAG luminance measurement).
#[inline]
pub fn composite_over(fg: Color, bg: Color) -> Color {
    let alpha = fg.a.clamp(0.0, 1.0);
    if alpha >= 1.0 {
        return Color { a: 1.0, ..fg };
    }
    if alpha <= 0.0 {
        return Color { a: 1.0, ..bg };
    }
    let fr = linear_to_srgb_channel(fg.r);
    let fg_g = linear_to_srgb_channel(fg.g);
    let fb = linear_to_srgb_channel(fg.b);
    let br = linear_to_srgb_channel(bg.r);
    let bg_g = linear_to_srgb_channel(bg.g);
    let bb = linear_to_srgb_channel(bg.b);
    Color {
        r: srgb_to_linear_channel(fr * alpha + br * (1.0 - alpha)),
        g: srgb_to_linear_channel(fg_g * alpha + bg_g * (1.0 - alpha)),
        b: srgb_to_linear_channel(fb * alpha + bb * (1.0 - alpha)),
        a: 1.0,
    }
}

/// Composites `fg` (potentially translucent) over an opaque `bg` using Porter-Duff source-over
/// in linear-light space (matching Rune when `srgb_blend` is disabled).
#[inline]
pub fn composite_over_linear(fg: Color, bg: Color) -> Color {
    let alpha = fg.a.clamp(0.0, 1.0);
    if alpha >= 1.0 {
        return Color { a: 1.0, ..fg };
    }
    if alpha <= 0.0 {
        return Color { a: 1.0, ..bg };
    }
    Color {
        r: (fg.r.clamp(0.0, 1.0) * alpha + bg.r.clamp(0.0, 1.0) * (1.0 - alpha)).clamp(0.0, 1.0),
        g: (fg.g.clamp(0.0, 1.0) * alpha + bg.g.clamp(0.0, 1.0) * (1.0 - alpha)).clamp(0.0, 1.0),
        b: (fg.b.clamp(0.0, 1.0) * alpha + bg.b.clamp(0.0, 1.0) * (1.0 - alpha)).clamp(0.0, 1.0),
        a: 1.0,
    }
}

/// Composites `fg` (potentially translucent) over an opaque `bg` in either sRGB
/// (`blends_srgb == true`) or linear-light (`blends_srgb == false`) space.
#[inline]
pub fn composite_over_for_blend(fg: Color, bg: Color, blends_srgb: bool) -> Color {
    if blends_srgb {
        composite_over(fg, bg)
    } else {
        composite_over_linear(fg, bg)
    }
}

/// WCAG 2.1 relative luminance (`0.0..=1.0`) for an opaque linear-light [`rune::Color`].
#[inline]
pub fn relative_luminance(c: Color) -> f32 {
    0.2126 * c.r.clamp(0.0, 1.0) + 0.7152 * c.g.clamp(0.0, 1.0) + 0.0722 * c.b.clamp(0.0, 1.0)
}

/// WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque linear-light colors.
#[inline]
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// WCAG 2.1 contrast ratio of `fg` (composited in sRGB if translucent) against an opaque
/// `surface`.
#[inline]
pub fn contrast_over(fg: Color, surface: Color) -> f32 {
    let effective = composite_over(fg, surface);
    contrast_ratio(effective, Color { a: 1.0, ..surface })
}

/// WCAG 2.1 contrast ratio of `fg` (composited in linear light if translucent) against an opaque
/// `surface`.
#[inline]
pub fn contrast_over_linear(fg: Color, surface: Color) -> f32 {
    let effective = composite_over_linear(fg, surface);
    contrast_ratio(effective, Color { a: 1.0, ..surface })
}

/// WCAG 2.1 contrast ratio of `fg` (composited in `blends_srgb` space if translucent) against an
/// opaque `surface`.
#[inline]
pub fn contrast_over_for_blend(fg: Color, surface: Color, blends_srgb: bool) -> f32 {
    let effective = composite_over_for_blend(fg, surface, blends_srgb);
    contrast_ratio(effective, Color { a: 1.0, ..surface })
}

/// Chooses a high-contrast foreground ink (`>= 4.5:1`) for any filled `surface`.
///
/// Prefers the palette's own dark (`dark_candidate`) or light (`light_candidate`) ink when it
/// reaches `4.5:1`, falling back to `Color::BLACK` or `Color::WHITE` (mathematically guaranteed
/// `>= 4.58:1` on every opaque sRGB color, including mid-greys such as `#777777`).
pub fn contrasting_ink(surface: Color, dark_candidate: Color, light_candidate: Color) -> Color {
    let surface_opaque = Color { a: 1.0, ..surface };
    let pure_dark = Color::BLACK;
    let pure_light = Color::WHITE;

    let dark_cr = contrast_over(dark_candidate, surface_opaque);
    let light_cr = contrast_over(light_candidate, surface_opaque);
    let pure_dark_cr = contrast_ratio(surface_opaque, pure_dark);
    let pure_light_cr = contrast_ratio(surface_opaque, pure_light);

    if pure_light_cr >= pure_dark_cr {
        if light_cr >= WCAG_AA_TEXT {
            light_candidate
        } else {
            pure_light
        }
    } else if dark_cr >= WCAG_AA_TEXT {
        dark_candidate
    } else {
        pure_dark
    }
}

/// Adjusts `fg` in OKLab by shifting lightness (preserving hue and gently desaturating only as
/// needed) by the minimum amount required to achieve `min_contrast` against `surface`.
///
/// `darken = true` shifts toward dark (for light surfaces); `darken = false` shifts toward light
/// (for dark surfaces). If the requested direction cannot satisfy `min_contrast` (for instance on
/// an extreme custom surface), falls back to the higher-contrast extreme (`Color::BLACK` or
/// `Color::WHITE`).
pub fn ensure_contrast(fg: Color, surface: Color, min_contrast: f32, darken: bool) -> Color {
    let fg_opaque = composite_over(fg, surface);
    let surface_opaque = Color { a: 1.0, ..surface };
    if contrast_ratio(fg_opaque, surface_opaque) >= min_contrast {
        return fg_opaque;
    }

    let search = |toward_dark: bool| -> Option<Color> {
        let lab = fg_opaque.to_oklab();
        let target_l = if toward_dark { 0.0_f32 } else { 1.0_f32 };
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        let mut best: Option<Color> = None;
        for _ in 0..18 {
            let mid = 0.5 * (lo + hi);
            let l = lab[0] + (target_l - lab[0]) * mid;
            let chroma_scale = (1.0 - 0.85 * mid * mid).max(0.0);
            let raw = Color::from_oklab([l, lab[1] * chroma_scale, lab[2] * chroma_scale, 1.0]);
            let cand = Color {
                r: raw.r.clamp(0.0, 1.0),
                g: raw.g.clamp(0.0, 1.0),
                b: raw.b.clamp(0.0, 1.0),
                a: 1.0,
            };
            if contrast_ratio(cand, surface_opaque) >= min_contrast {
                best = Some(cand);
                hi = mid;
            } else {
                lo = mid;
            }
        }
        best
    };

    if let Some(found) = search(darken) {
        return found;
    }
    if let Some(found) = search(!darken) {
        return found;
    }

    // Mathematical ceiling: whichever of black or white contrasts better against `surface`.
    if contrast_ratio(Color::WHITE, surface_opaque) >= contrast_ratio(Color::BLACK, surface_opaque)
    {
        Color::WHITE
    } else {
        Color::BLACK
    }
}

/// Ensures `fg` meets `min_contrast` against every surface in `surfaces`.
///
/// Checks both lightness directions when multiple surfaces span mid-luminance so adversarial
/// palettes still maximize the worst-case contrast across all planes.
pub fn ensure_contrast_on_all(
    fg: Color,
    surfaces: &[Color],
    min_contrast: f32,
    darken: bool,
) -> Color {
    if surfaces.is_empty() {
        return fg;
    }
    let min_cr = |c: Color| -> f32 {
        surfaces
            .iter()
            .map(|&s| contrast_over(c, s))
            .fold(f32::INFINITY, f32::min)
    };
    if min_cr(fg) >= min_contrast {
        return fg;
    }

    let solve_dir = |toward_dark: bool| -> Color {
        let mut cur = fg;
        for &s in surfaces {
            if contrast_over(cur, s) < min_contrast {
                cur = ensure_contrast(cur, s, min_contrast, toward_dark);
            }
        }
        cur
    };

    let primary = solve_dir(darken);
    if min_cr(primary) >= min_contrast {
        return primary;
    }
    let opposite = solve_dir(!darken);
    if min_cr(opposite) >= min_contrast {
        return opposite;
    }

    // Pick whichever extreme maximizes minimum contrast across all surfaces.
    let candidates = [primary, opposite, Color::BLACK, Color::WHITE];
    candidates
        .into_iter()
        .max_by(|&a, &b| min_cr(a).total_cmp(&min_cr(b)))
        .unwrap_or(primary)
}

/// Parses `#rgb`, `#rrggbb`, `#rrggbbaa`, or `rgb(r, g, b)` into a packed `0xRRGGBB` sRGB integer.
pub fn parse_css_hex_color(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if !s.is_ascii() {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        match hex.len() {
            3 | 4 => {
                let r = u32::from_str_radix(&hex[0..1], 16).ok()?;
                let g = u32::from_str_radix(&hex[1..2], 16).ok()?;
                let b = u32::from_str_radix(&hex[2..3], 16).ok()?;
                Some(((r * 17) << 16) | ((g * 17) << 8) | (b * 17))
            }
            6 | 8 => u32::from_str_radix(&hex[..6], 16).ok(),
            _ => None,
        }
    } else if let Some(inner) = s
        .strip_prefix("rgb(")
        .or_else(|| s.strip_prefix("rgba("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let mut parts = inner
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter(|p| !p.is_empty());
        let r = parts.next()?.parse::<u8>().ok()? as u32;
        let g = parts.next()?.parse::<u8>().ok()? as u32;
        let b = parts.next()?.parse::<u8>().ok()? as u32;
        Some((r << 16) | (g << 8) | b)
    } else {
        None
    }
}
