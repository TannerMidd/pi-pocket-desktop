//! Deterministic, cross-platform headless Rune render + structural golden snapshot tests across
//! Pocket Dark, Pocket Light, Lantern, and Comfortable/Compact/Tight densities.
//!
//! ## Cross-platform portability contract (Linux / macOS / Windows, x86_64 / ARM64)
//!
//! Headless scenes pin every host-dependent Rune setting:
//! - `RendererKind::Cpu` (no GPU adapter variance)
//! - `FontSmoothing::Off` (pure-Rust analytic `ApplePipeline::UNSMOOTHED` outline rasterization
//!   with zero OS `cfg!` branches in placement or mask sizing, avoiding Rune's OS-dependent
//!   `FontSmoothing::default()` split between macOS `On` and Linux/Windows `WindfoilChromium` as
//!   well as `WindfoilChromium`'s non-macOS TrueType vertical hinting)
//! - Isolated `rune::text::TextSystem::with_config` loading ONLY bundled SIL OFL 1.1 WOFF2 fonts
//!   (`Geist`, `JetBrains Mono`) with `.bundled_fonts(false)` and `.system_fonts(false)`, plus
//!   ASCII-safe golden labels (avoiding `Route::Keyboard` symbols like `⌘` that Rune routes to
//!   macOS `.SF NS` ahead of bundled faces)
//! - `set_system_reduced_motion(true)`
//!
//! Visual regression checking uses a kind-aware, platform-neutral semantic paint digest
//! ([`hash_scaled_paint`], manifest `schema_version: 4`) that hashes every [`rune::render::Kind`]'s
//! visible semantics (geometry, colors, borders, radii, edge softness, filtered glyph mask
//! dimensions `uv.zw`, positive-UV shadow cutouts, layer cutouts, affine translations, perspective
//! homography coefficients, element-shader `logical_size` and texture crop spans, gradients,
//! opacity, clips, fades, z-order, and per-kind counts) while intentionally excluding only
//! genuinely nonvisual rasterizer/atlas/cache metadata (documented per kind on [`hash_instance`]).
//!
//! Every scene verifies:
//! - Zero `a11y_audit()` violations
//! - Zero `paint_keep_mismatches()` on CPU
//! - Zero `backdrop_filters` (preserving 60Hz/120Hz headroom)
//! - Zero horizontal overflows across viewports
//! - `>= 24×24pt` WCAG 2.2 AA hit-target floor on every interactive control
//! - Exact match against checked-in compact golden manifest `tests/goldens/manifest.json`
//!   (regenerate with `PP_DESIGN_UPDATE_GOLDENS=1 cargo test -p pp-design --test golden_snapshots`)

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use pp_design::a11y::MIN_HIT_TARGET;
use pp_design::icons::IconId;
use pp_design::motion::MotionPref;
use pp_design::primitives::{
    Availability, Badge, BadgeTone, Banner, BannerTone, Button, Card, CardTone, Checkbox,
    ContextMenu, ControlSize, DiffFileStatus, DiffFrame, DiffHunk, DiffLayoutMode, DiffLine, Ds,
    EmptyState, GroupedListIndex, IconButton, Keycap, ListRow, MenuItem, MetricTile, MetricTone,
    ModalShell, Popover, ProgressBar, ProgressTone, SearchField, SectionCard, SegmentItem,
    SegmentedControl, StatusDot, StickyGroupHeader, Switch, Table, TableAlign, TableColumn,
    TableRow, TagChip, TextArea, TextField, Toast, ToastTone, Toggle, VirtualEntry, VirtualList,
    Well, sheet_footer, sheet_header_with_actions,
};
use pp_design::tokens::{Density, ThemeSpec, resolve_theme, to_srgb_u32};
use pp_design::typography::{
    DEFAULT_MONO_STACK, DEFAULT_SANS_STACK, MONO_PRIMARY, SANS_PRIMARY, core_font_bytes,
};
use rune::render::{
    BACKDROP_FILTER_PARAM, ElementShaderDraw, ElementShaderTexture, Instance, Kind,
    LAYER_DROP_SHADOW_PARAM, LAYER_FADE_STOPS_PARAM, LAYER_MASK_PARAM, LAYER_MOTION_BLUR_PARAM,
    LAYER_SCROLL_FADE_BLUR_PARAM, LAYER_SHADER_PARAM, MAX_SHADER_TEXTURES, pack_u64_f32,
};
use rune::text::{FontConfig as RuneFontConfig, TextSystem};
use rune::{
    Color, Cx, El, Env, Family, FontSmoothing, Key, KeyEvent, Mods, RendererKind, Runtime,
    ScaledPaint, ShaderPending, ShaderSpec, TextEdit, col, row, text,
};
use serde::{Deserialize, Serialize};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// Sentinel placed in `Instance::params[3]` on `Kind::Layer` records sealed by `El::cache()`.
const LAYER_CACHE_PARAM: f32 = 1.0;

#[inline]
fn fnv_u64(hash: &mut u64, value: u64) {
    for b in value.to_le_bytes() {
        *hash ^= b as u64;
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

#[inline]
fn fnv_str(hash: &mut u64, s: &str) {
    fnv_u64(hash, s.len() as u64);
    for b in s.as_bytes() {
        *hash ^= *b as u64;
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

const MANIFEST_SCHEMA_VERSION: u32 = 4;

#[inline]
fn q_scaled(v: f32, scale: f64) -> i64 {
    if v.is_finite() {
        (f64::from(v) * scale).round() as i64
    } else if v.is_nan() {
        i64::MIN
    } else if v.is_sign_positive() {
        i64::MAX
    } else {
        i64::MIN + 1
    }
}

#[inline]
fn q_px(v: f32) -> i64 {
    q_scaled(v, 2.0)
}

#[inline]
fn q_col(v: f32) -> i64 {
    q_scaled(v, 255.0)
}

#[inline]
fn q_param(v: f32) -> i64 {
    q_scaled(v, 1_000.0)
}

/// High-resolution quantizer (`1e-6`) for projective homography row-2 coefficients (`h20`, `h21`,
/// `h22`), which typically have magnitude `~1/perspective_px` (`1e-4..1e-2`) and would collapse
/// under `q_param`'s `1e-3` step.
#[inline]
fn q_proj(v: f32) -> i64 {
    q_scaled(v, 1_000_000.0)
}

#[inline]
fn fnv_px4(h: &mut u64, values: [f32; 4]) {
    for v in values {
        fnv_u64(h, q_px(v) as u64);
    }
}

#[inline]
fn fnv_col4(h: &mut u64, values: [f32; 4]) {
    for v in values {
        fnv_u64(h, q_col(v) as u64);
    }
}

#[inline]
fn fnv_param4(h: &mut u64, values: [f32; 4]) {
    for v in values {
        fnv_u64(h, q_param(v) as u64);
    }
}

#[inline]
fn fnv_fade(h: &mut u64, fade: [u32; 4]) {
    for word in fade {
        fnv_u64(h, u64::from(word));
    }
}

const fn kind_name(kind: Option<Kind>) -> &'static str {
    match kind {
        Some(Kind::Rect) => "rect",
        Some(Kind::Shadow) => "shadow",
        Some(Kind::Glyph) => "glyph",
        Some(Kind::Inset) => "inset",
        Some(Kind::Gradient) => "gradient",
        Some(Kind::Segment) => "segment",
        Some(Kind::Triangle) => "triangle",
        Some(Kind::Image) => "image",
        Some(Kind::Layer) => "layer",
        Some(Kind::LayerEnd) => "layer_end",
        Some(Kind::Dashed) => "dashed",
        Some(Kind::Radial) => "radial",
        Some(Kind::Effect) => "effect",
        Some(Kind::BackdropBlur) => "backdrop_blur",
        None => "unknown",
    }
}

fn count_kinds(paint: &ScaledPaint) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for inst in &paint.instances {
        *counts
            .entry(kind_name(inst.kind()).to_string())
            .or_insert(0) += 1;
    }
    counts
}

/// Hashes one [`Instance`]'s platform-neutral visible semantics by exhaustive [`Kind`] dispatch,
/// audited against Rune `24865d7` (`crates/rune-paint/shaders/shader.wgsl`, `clip.wgsl`,
/// `backdrop_composite.wgsl`, `crates/rune-paint/src/{instance,bounds,homography,effects_pod,
/// backdrop_math,subtree_capture,shader_spec}.rs`, `crates/rune-render-core/src/element_shader/
/// abi.rs`, and `crates/rune-cpu-boot/src/{bin,shade,raster/glyph}.rs`).
///
/// Exact nonvisual / unused fields ignored per kind (and why):
/// - `Kind::Rect`: unused `uv[1..4]` sentinel lanes in slant mode (`uv[2] == 0.0 && uv[3] < 0.0`,
///   where `shader.wgsl` reads only `uv.x` as `tan(radians)`).
/// - `Kind::Shadow`: `border`, `params[0]`, `params[3]`, and `uv` when `uv[2] == 0.0` (never read
///   by `shader.wgsl` or `cpu_boot`; `uv[2] < 0.0` band windows and `uv[2] > 0.0` interior
///   cutout holes ARE hashed).
/// - `Kind::Glyph`: `uv[0..2]` (glyph atlas packing origin), `uv[3]` when `uv[2] <= 0.0` (unread
///   outside filtered mode), `params[2]` (atlas overflow page index), `params[3]` (OS coverage
///   gamma exponent), `border` (Windfoil outline store `[record, hint, radius, coverage]`), and
///   `radii` (atlas LCD flag / outline `[pen, scale, zoom]`). Filtered glyph/icon mask dimensions
///   `uv[2..4]` (when `uv[2] > 0.0`, read as `span` in `raster/glyph.rs:120-126` and
///   `shader.wgsl:751-756`) and the filtered-mode flag ARE hashed.
/// - `Kind::Inset`: `border`, `params[3]`, `uv[2..4]` (never read by `shader.wgsl` or `cpu_boot`).
/// - `Kind::Gradient`: none (every field has visible effect, including `params[2]` edge softness).
/// - `Kind::Segment`: `border`, `params[3]`, `uv` (never read by `shader.wgsl` or `cpu_boot`).
/// - `Kind::Triangle`: `border`, `params[2]`, `params[3]`, `uv[2..4]` (never read by shader/CPU).
/// - `Kind::Image`: `uv[0..2]` (image atlas packing origin) and `params[0]` (image atlas page
///   index). Source texel dimensions `uv[2..4]`, placement `border`, flags `params[2]`, and wrap
///   mode `params[3]` ARE hashed.
/// - `Kind::Layer`:
///   - When `params[3] == 1.0` (`El::cache()`): `radii` (`pack_u64_f32(node_id)`) and `uv`
///     (`pack_u64_f32(cache_sig)`) are internal cache-residency keys (`bin.rs:257,276`,
///     `scan.rs:469,601`), never rendered as cutout holes.
///   - When `params[3] == LAYER_SHADER_PARAM` (`2.0`): `uv` carries `ElementShaderDraw::state_hash`
///     which includes auxiliary texture atlas `page`/`atlas_uv.xy`/`content_tag`
///     (`subtree_capture.rs:130-139`), so `uv` is skipped on the instance and all portable shader
///     inputs (including `logical_size` and auxiliary texture crop span `atlas_uv[2..4]`) are
///     hashed from `ScaledPaint::element_shaders` in [`hash_scaled_paint`].
///   - For all non-cache layers (`params[3] != 1.0`), `radii` IS the visible `El::cutout_circle`
///     hole (`hole_alpha` in `shader.wgsl:529`, `clip.wgsl:246`, `bin.rs:257`) and IS hashed.
///   - Affine (`3.0`) and perspective (`5.0`) layers hash `uv[0..2]` translation (`[tx, ty]` /
///     `[h02, h12]`); perspective (`5.0`) also hashes `fill[0..3]` (`[h20, h21, h22]`).
///   - Non-perspective, non-fade-stops layers ignore unused `fill[0..3]`; plain/fade-stops layers
///     ignore unused `uv[0..2]` while hashing `uv[2..4]` scaled content dimensions when `uv[2] > 0`.
/// - `Kind::LayerEnd`: all payload fields are always zeroed and unread; scope/order/position in
///   the painter stream is preserved by hashing the `Kind::LayerEnd` discriminant at its stream
///   index.
/// - `Kind::Dashed`: `params[3]` (unused); in text-decoration mode (`uv[3] > 0.5`), `radii` and
///   `border` are unread by `deco_line_cov`.
/// - `Kind::Radial`: none (every field has visible effect, including `params[2]` edge softness).
/// - `Kind::Effect`: none (all fields carry mark, slant, bleed, scale, opacity, backdrop flag,
///   packed 24-bit CPU fallback colors/border, or custom `uv` data).
/// - `Kind::BackdropBlur`: `fill[0..3]`, `border`, and `uv` when `params[2] == 0.0` (unread; when
///   `params[2] == BACKDROP_FILTER_PARAM`, `uv` carries the deterministic `ColorMatrix` filter
///   `state_hash` and IS hashed).
fn hash_instance(h: &mut u64, inst: &Instance) {
    match inst.kind() {
        Some(Kind::Rect) => {
            fnv_u64(h, u64::from(Kind::Rect.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_col4(h, inst.fill);
            fnv_col4(h, inst.border);
            fnv_u64(h, q_px(inst.params[0]) as u64); // border width
            fnv_u64(h, q_param(inst.params[2]) as u64); // edge softness (`shader.wgsl:548`)
            fnv_u64(h, q_col(inst.params[3]) as u64); // opacity (`border_over`)
            // `uv` encodes slant (`uv[2] == 0.0 && uv[3] < 0.0`, `shader.wgsl:541`), band window
            // (`uv[2] < 0.0`, `shader.wgsl:77`), or per-side border widths (`[t, r, b, l]`).
            if inst.uv[2] == 0.0 && inst.uv[3] < 0.0 {
                fnv_u64(h, 1);
                fnv_u64(h, q_param(inst.uv[0]) as u64);
            } else if inst.uv[2] < 0.0 {
                fnv_u64(h, 2);
                fnv_px4(h, inst.uv);
            } else {
                fnv_u64(h, 0);
                fnv_px4(h, inst.uv);
            }
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::Shadow) => {
            fnv_u64(h, u64::from(Kind::Shadow.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii); // per-corner radii, or `[shadow_r, _, _, hole_r]` when `uv[2] > 0`
            fnv_col4(h, inst.fill);
            fnv_u64(h, q_param(inst.params[2]) as u64); // Gaussian sigma
            if inst.uv[2] < 0.0 {
                // Band window clamp (`shader.wgsl:77-80`, `bounds.rs:440`).
                fnv_u64(h, 1);
                fnv_px4(h, inst.uv);
            } else if inst.uv[2] > 0.0 {
                // Positive-UV interior cutout hole (`shader.wgsl:571-576`).
                fnv_u64(h, 2);
                fnv_px4(h, inst.uv);
            } else {
                fnv_u64(h, 0);
            }
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::Glyph) => {
            fnv_u64(h, u64::from(Kind::Glyph.as_u8()));
            fnv_px4(h, inst.rect); // device-pixel glyph/icon placement & bounds
            fnv_col4(h, inst.fill); // premultiplied glyph color & alpha
            fnv_u64(h, q_param(inst.params[0]) as u64); // rotation angle (`turn`)
            // Filtered glyph/icon mask span (`crates/rune-cpu-boot/src/raster/glyph.rs:120-126`,
            // `crates/rune-paint/shaders/shader.wgsl:751-756`): `uv[2] > 0.0` enables bilinear
            // filtering over mask span `[uv[2], uv[3]]`; `uv[0..2]` is only atlas packing origin.
            if inst.uv[2] > 0.0 {
                fnv_u64(h, 1);
                fnv_u64(h, q_px(inst.uv[2]) as u64); // filtered mask span width (texels)
                fnv_u64(h, q_px(inst.uv[3]) as u64); // filtered mask span height (texels)
            } else {
                fnv_u64(h, 0);
            }
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
            // Skip `uv[0..2]` (atlas packing origin), `uv[3]` when `uv[2] <= 0.0` (unread),
            // `params[2]` (atlas page), `params[3]` (OS coverage gamma exponent), `border`
            // (outline-store metadata), and `radii` (LCD/outline flags).
        }
        Some(Kind::Inset) => {
            fnv_u64(h, u64::from(Kind::Inset.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_col4(h, inst.fill);
            fnv_u64(h, q_param(inst.params[0]) as u64); // spread
            fnv_u64(h, q_param(inst.params[2]) as u64); // sigma (`< 0.3` sharp vs blurred)
            fnv_u64(h, q_px(inst.uv[0]) as u64); // offset x
            fnv_u64(h, q_px(inst.uv[1]) as u64); // offset y
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::Gradient) => {
            fnv_u64(h, u64::from(Kind::Gradient.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_col4(h, inst.fill); // top/fill color
            fnv_col4(h, inst.border); // top border color
            fnv_col4(h, inst.uv); // bottom premultiplied gradient color
            fnv_u64(h, q_px(inst.params[0]) as u64); // border width
            fnv_u64(h, q_param(inst.params[2]) as u64); // edge softness (`shader.wgsl:740`)
            fnv_u64(h, q_col(inst.params[3]) as u64); // opacity (`border_over`)
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::Segment) => {
            fnv_u64(h, u64::from(Kind::Segment.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii); // [x0, y0, x1, y1]
            fnv_col4(h, inst.fill);
            fnv_u64(h, q_param(inst.params[0]) as u64); // half width (preserves < 0.5 px hairlines)
            fnv_u64(h, q_param(inst.params[2]) as u64); // round cap flag
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::Triangle) => {
            fnv_u64(h, u64::from(Kind::Triangle.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii); // [ax, ay, bx, by]
            fnv_u64(h, q_px(inst.uv[0]) as u64); // cx
            fnv_u64(h, q_px(inst.uv[1]) as u64); // cy
            fnv_col4(h, inst.fill);
            fnv_u64(h, q_param(inst.params[0]) as u64); // antialiased-edge mask
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::Image) => {
            fnv_u64(h, u64::from(Kind::Image.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_col4(h, inst.fill); // opacity / tint
            fnv_px4(h, inst.border); // wrapped placement rect
            fnv_u64(h, q_param(inst.params[2]) as u64); // image flags bitmask
            fnv_u64(h, q_param(inst.params[3]) as u64); // wrap mode
            fnv_u64(h, q_px(inst.uv[2]) as u64); // source image texel width
            fnv_u64(h, q_px(inst.uv[3]) as u64); // source image texel height
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
            // Skip `uv[0..2]` (image atlas packing origin) and `params[0]` (image atlas page).
        }
        Some(Kind::Layer) => {
            fnv_u64(h, u64::from(Kind::Layer.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_u64(h, q_col(inst.fill[3]) as u64); // layer opacity
            fnv_param4(h, inst.border); // turned `[0, angle, px, py]` / affine `[a,b,c,d]` / perspective `[h00,h01,h10,h11]`
            fnv_u64(h, q_param(inst.params[0]) as u64); // blend / isolation flags
            fnv_u64(h, q_param(inst.params[2]) as u64); // layer blur sigma
            let mode_bits = inst.params[3].to_bits();
            fnv_u64(h, q_param(inst.params[3]) as u64); // layer mode sentinel

            let is_cache = mode_bits == LAYER_CACHE_PARAM.to_bits();
            if !is_cache {
                // Every non-cache layer evaluates `hole_alpha(screen, i.radii)` for
                // `El::cutout_circle` (`shader.wgsl:529`, `clip.wgsl:246`, `bin.rs:257`,
                // `scan.rs:601`). Cached layers (`params[3] == 1.0`) store `pack_u64_f32(node_id)`
                // in `radii` and `pack_u64_f32(sig)` in `uv` (internal cache keys only).
                fnv_px4(h, inst.radii);
            }

            if inst.is_perspective_layer() {
                // 3×3 projective homography (`bounds.rs:472-489`, `homography.rs:10-18`):
                // `uv[0..2] = [h02, h12]`, `fill[0..3] = [h20, h21, h22]`.
                fnv_u64(h, q_px(inst.uv[0]) as u64);
                fnv_u64(h, q_px(inst.uv[1]) as u64);
                fnv_u64(h, q_proj(inst.fill[0]) as u64);
                fnv_u64(h, q_proj(inst.fill[1]) as u64);
                fnv_u64(h, q_proj(inst.fill[2]) as u64);
                if inst.uv[2] > 0.0 {
                    fnv_u64(h, 1);
                    fnv_u64(h, q_px(inst.uv[2]) as u64);
                    fnv_u64(h, q_px(inst.uv[3]) as u64);
                } else {
                    fnv_u64(h, 0);
                }
            } else if inst.is_affine_layer() {
                // 2×3 affine transform (`bounds.rs:453-470`): `uv[0..2] = [tx, ty]`.
                fnv_u64(h, q_px(inst.uv[0]) as u64);
                fnv_u64(h, q_px(inst.uv[1]) as u64);
                if inst.uv[2] > 0.0 {
                    fnv_u64(h, 1);
                    fnv_u64(h, q_px(inst.uv[2]) as u64);
                    fnv_u64(h, q_px(inst.uv[3]) as u64);
                } else {
                    fnv_u64(h, 0);
                }
            } else if mode_bits == LAYER_FADE_STOPS_PARAM.to_bits() {
                // Per-layer explicit `ScrollFade::stops` (`instance.rs:388-393, 508-537`).
                fnv_u64(h, q_param(inst.fill[0]) as u64);
                fnv_u64(h, q_param(inst.fill[1]) as u64);
                if inst.uv[2] > 0.0 {
                    fnv_u64(h, 1);
                    fnv_u64(h, q_px(inst.uv[2]) as u64);
                    fnv_u64(h, q_px(inst.uv[3]) as u64);
                } else {
                    fnv_u64(h, 0);
                }
            } else if mode_bits == LAYER_MASK_PARAM.to_bits()
                || mode_bits == LAYER_MOTION_BLUR_PARAM.to_bits()
                || mode_bits == LAYER_SCROLL_FADE_BLUR_PARAM.to_bits()
                || mode_bits == LAYER_DROP_SHADOW_PARAM.to_bits()
            {
                // Deterministic geometric/color `state_hash` packed into `uv` (`effects_pod.rs`).
                fnv_param4(h, inst.uv);
            } else if !is_cache && mode_bits != LAYER_SHADER_PARAM.to_bits() {
                // Plain / turned / cutout layer (`shader.wgsl:517`): scaled content size in
                // `uv[2..4]` when `uv[2] > 0.0`.
                if inst.uv[2] > 0.0 {
                    fnv_u64(h, 1);
                    fnv_u64(h, q_px(inst.uv[2]) as u64);
                    fnv_u64(h, q_px(inst.uv[3]) as u64);
                } else {
                    fnv_u64(h, 0);
                }
            }

            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::LayerEnd) => {
            fnv_u64(h, u64::from(Kind::LayerEnd.as_u8()));
        }
        Some(Kind::Dashed) => {
            fnv_u64(h, u64::from(Kind::Dashed.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_col4(h, inst.fill);
            fnv_u64(h, q_param(inst.params[0]) as u64); // border width or decoration thickness
            fnv_u64(h, q_param(inst.params[2]) as u64); // edge softness (`shader.wgsl:61, 623`)
            fnv_param4(h, inst.uv); // `[dash, gap, phase, 0]` or `[period, aux, phase, mode]`
            if inst.uv[3] > 0.5 {
                // Analytic 1-quad text decoration line (`shader.wgsl:617-619`).
                fnv_u64(h, 1);
            } else {
                // Dashed border ring (`shader.wgsl:620-629`).
                fnv_u64(h, 0);
                fnv_px4(h, inst.radii);
                fnv_col4(h, inst.border);
            }
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::Radial) => {
            fnv_u64(h, u64::from(Kind::Radial.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_col4(h, inst.fill);
            fnv_col4(h, inst.border);
            fnv_u64(h, q_param(inst.params[0]) as u64); // t0
            fnv_u64(h, q_param(inst.params[2]) as u64); // edge softness (`shader.wgsl:61, 588`)
            fnv_u64(h, q_param(inst.params[3]) as u64); // t1
            fnv_param4(h, inst.uv); // radial/conic/linear parameters
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::Effect) => {
            fnv_u64(h, u64::from(Kind::Effect.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            for v in &inst.fill[..3] {
                fnv_u64(h, q_param(*v) as u64); // packed 24-bit integer CPU fallback RGBA8 tags
            }
            fnv_u64(h, q_col(inst.fill[3]) as u64); // slot opacity
            fnv_param4(h, inst.border); // `[mark_lo, mark_hi, slant, fallback_border_width]`
            fnv_u64(h, q_param(inst.params[0]) as u64); // backdrop copy flag
            fnv_u64(h, q_param(inst.params[2]) as u64); // bleed
            fnv_u64(h, q_param(inst.params[3]) as u64); // slot scale
            fnv_param4(h, inst.uv); // `EffectSite::data`
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::BackdropBlur) => {
            fnv_u64(h, u64::from(Kind::BackdropBlur.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_u64(h, q_col(inst.fill[3]) as u64); // opacity
            fnv_u64(h, q_param(inst.params[0]) as u64); // blur sigma
            fnv_u64(h, q_param(inst.params[2]) as u64); // vibrancy filter sentinel (`BACKDROP_FILTER_PARAM`)
            fnv_u64(h, q_param(inst.params[3]) as u64); // scale
            if inst.params[2].to_bits() == BACKDROP_FILTER_PARAM.to_bits() || inst.params[2] != 0.0
            {
                fnv_u64(h, 1);
                fnv_param4(h, inst.uv); // deterministic `ColorMatrix` filter `state_hash`
            } else {
                fnv_u64(h, 0);
            }
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        None => {
            fnv_u64(h, 0xff);
            fnv_u64(h, u64::from(inst.params[1].to_bits()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_col4(h, inst.fill);
            fnv_col4(h, inst.border);
            fnv_param4(h, inst.params);
            fnv_param4(h, inst.uv);
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
    }
}

/// Computes a deterministic, platform-neutral 64-bit semantic visual digest over a Rune
/// [`ScaledPaint`] stream.
///
/// Hashes canvas size, blend space, global scroll-fade stops, instance count, painter order,
/// portable `element_shaders` side-table entries (including `logical_size` passed to shaders as
/// `u_rune.size` in `crates/rune-render-core/src/element_shader/abi.rs:91-94` and auxiliary
/// texture crop span `atlas_uv[2..4]`, while excluding nonvisual `page`, atlas origin
/// `atlas_uv[0..2]`, residency `content_tag`, and `state_hash`), and each instance's
/// kind-specific visible semantics while skipping only genuinely nonvisual metadata.
fn hash_scaled_paint(paint: &ScaledPaint) -> String {
    let mut h = FNV_OFFSET;
    fnv_u64(&mut h, paint.size.0 as u64);
    fnv_u64(&mut h, paint.size.1 as u64);
    fnv_u64(&mut h, u64::from(paint.srgb_blend));
    fnv_u64(&mut h, q_param(paint.fade_stops[0]) as u64);
    fnv_u64(&mut h, q_param(paint.fade_stops[1]) as u64);
    fnv_u64(&mut h, paint.element_shaders.len() as u64);
    for sh in &paint.element_shaders {
        fnv_u64(&mut h, u64::from(sh.layer_instance));
        fnv_u64(&mut h, sh.spec.content_hash());
        // Logical element size in view points (`u_rune.size` in `element_shader/abi.rs:91-94`).
        fnv_u64(&mut h, q_param(sh.logical_size[0]) as u64);
        fnv_u64(&mut h, q_param(sh.logical_size[1]) as u64);
        fnv_px4(&mut h, sh.element_rect);
        fnv_u64(&mut h, q_param(sh.scale) as u64);
        fnv_u64(&mut h, q_param(sh.time) as u64);
        fnv_u64(&mut h, u64::from(sh.param_count));
        fnv_u64(&mut h, u64::from(sh.pending as u8));
        let active_vecs = (sh.param_count as usize).div_ceil(4).min(sh.params.len());
        for v in &sh.params[..active_vecs] {
            fnv_param4(&mut h, *v);
        }
        for tex in &sh.textures {
            fnv_u64(&mut h, u64::from(tex.page.is_some()));
            if tex.page.is_some() {
                // Skip `tex.page`, `tex.atlas_uv[0..2]` (atlas allocation origin), and
                // `tex.content_tag` (process-global `Pixels` id + per-atlas `upload_rev`,
                // never uploaded to `ShaderTexUniform`); hash all visible shader inputs
                // including sampled crop/mip texel span `tex.atlas_uv[2..4]`.
                if tex.atlas_uv[2] > 0.0 && tex.atlas_uv[3] > 0.0 {
                    fnv_u64(&mut h, 1);
                    fnv_u64(&mut h, q_px(tex.atlas_uv[2]) as u64);
                    fnv_u64(&mut h, q_px(tex.atlas_uv[3]) as u64);
                } else {
                    fnv_u64(&mut h, 0);
                }
                fnv_px4(&mut h, tex.place_rect);
                fnv_u64(&mut h, q_px(tex.size[0]) as u64);
                fnv_u64(&mut h, q_px(tex.size[1]) as u64);
                fnv_u64(&mut h, u64::from(tex.flags));
            }
        }
    }
    fnv_u64(&mut h, paint.instances.len() as u64);
    for inst in &paint.instances {
        hash_instance(&mut h, inst);
    }
    format!("{h:016x}")
}

/// Computes a deterministic 64-bit structural digest over mounted keyed elements (key, role,
/// quantized bounds, accessible label, and interactive flags).
fn hash_element_tree<S: 'static>(rt: &Runtime<S>) -> (String, usize) {
    let mut entries: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.key.is_some())
        .collect();
    entries.sort_by(|a, b| {
        a.key
            .cmp(&b.key)
            .then_with(|| q_px(a.rect[1]).cmp(&q_px(b.rect[1])))
            .then_with(|| q_px(a.rect[0]).cmp(&q_px(b.rect[0])))
    });

    let mut h = FNV_OFFSET;
    fnv_u64(&mut h, entries.len() as u64);
    for e in &entries {
        fnv_str(&mut h, e.key.as_deref().unwrap_or(""));
        fnv_str(&mut h, e.role);
        fnv_str(&mut h, e.label.as_deref().unwrap_or(""));
        for v in e.rect {
            fnv_u64(&mut h, q_px(v) as u64);
        }
        fnv_u64(&mut h, e.disabled as u64);
        fnv_u64(&mut h, e.focusable as u64);
        fnv_u64(
            &mut h,
            e.expanded.map(|b| if b { 2 } else { 1 }).unwrap_or(0),
        );
    }
    (format!("{h:016x}"), entries.len())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct GoldenEntry {
    viewport: [u32; 2],
    scale_x100: u32,
    paint_size: [u32; 2],
    keyed_elements: usize,
    instance_count: usize,
    kind_counts: BTreeMap<String, usize>,
    structure_hash: String,
    paint_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    focused_key: Option<String>,
    surface_pane: String,
    ink_text: String,
    accent_fill: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct GoldenManifest {
    schema_version: u32,
    entries: BTreeMap<String, GoldenEntry>,
}

fn manifest_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("goldens")
        .join("manifest.json")
}

fn isolated_text_system(
    sans: &str,
    mono: &str,
    bundled_rune_defaults: bool,
    system_fonts: bool,
) -> TextSystem {
    let fonts = core_font_bytes();
    TextSystem::with_config(
        RuneFontConfig::new()
            .fonts(&fonts)
            .bundled_fonts(bundled_rune_defaults)
            .families(sans, mono)
            .system_fonts(system_fonts),
    )
}

fn configure_headless_runtime<S: 'static>(rt: &mut Runtime<S>) {
    rt.set_renderer_kind(RendererKind::Cpu);
    // Pin an OS-independent analytic rasterization mode (`ApplePipeline::UNSMOOTHED`): Rune's
    // `FontSmoothing::default()` switches between `On` on macOS and `WindfoilChromium` on
    // Linux/Windows, and `WindfoilChromium` itself branches on `cfg!(not(target_os = "macos"))`
    // for vertical TrueType hinting. `FontSmoothing::Off` runs identical pure-Rust arithmetic on
    // every OS without consulting host `AppleFontSmoothing` preferences.
    rt.set_font_smoothing(FontSmoothing::Off);
    rt.set_system_reduced_motion(true);
}

fn new_headless_runtime_with_fonts<S: 'static>(
    state: S,
    view: fn(&S, &mut Cx<S>) -> El,
    viewport: (f32, f32),
    scale: f32,
    text: TextSystem,
) -> Runtime<S> {
    assert!(
        text.is_isolated(),
        "headless golden runtime must use an isolated TextSystem"
    );
    let mut rt = Runtime::with_text(state, view, viewport, Env::new(true, scale), text);
    configure_headless_runtime(&mut rt);
    rt
}

fn new_bundled_only_runtime(
    scene: SceneKind,
    spec: ThemeSpec,
    viewport: (f32, f32),
    scale: f32,
) -> Runtime<SnapshotState> {
    let text = isolated_text_system(DEFAULT_SANS_STACK, DEFAULT_MONO_STACK, false, false);
    assert!(
        !text.system_fonts_allowed(),
        "golden capture TextSystem must disable OS system font discovery"
    );
    new_headless_runtime_with_fonts(
        SnapshotState::new(scene, spec, viewport.0),
        render_snapshot_scene,
        viewport,
        scale,
        text,
    )
}

#[derive(Clone, Copy)]
enum SceneKind {
    ControlsMatrix,
    ComponentGallery,
    OverlaysAndFocus,
    PopoverAndMenu,
    DataAndDiff,
    VirtualSidebar,
}

impl SceneKind {
    const fn id(self) -> &'static str {
        match self {
            Self::ControlsMatrix => "controls_matrix",
            Self::ComponentGallery => "component_gallery",
            Self::OverlaysAndFocus => "overlays_and_focus",
            Self::PopoverAndMenu => "popover_and_menu",
            Self::DataAndDiff => "data_and_diff",
            Self::VirtualSidebar => "virtual_sidebar",
        }
    }
}

struct SnapshotState {
    scene: SceneKind,
    spec: ThemeSpec,
    viewport_w: f32,
    field: TextEdit,
    invalid_field: TextEdit,
    notes: TextEdit,
    search: TextEdit,
    empty_search: TextEdit,
    popover_open: bool,
    modal_open: bool,
}

impl SnapshotState {
    fn new(scene: SceneKind, spec: ThemeSpec, viewport_w: f32) -> Self {
        Self {
            scene,
            spec: spec.with_motion(MotionPref::Reduced, true),
            viewport_w,
            field: TextEdit::new("pi-pocket"),
            invalid_field: TextEdit::new("bad/token"),
            notes: TextEdit::new("Deterministic golden text area"),
            search: TextEdit::new("tokens"),
            empty_search: TextEdit::new(""),
            popover_open: true,
            modal_open: matches!(scene, SceneKind::OverlaysAndFocus),
        }
    }
}

fn render_snapshot_scene(s: &SnapshotState, cx: &mut Cx<SnapshotState>) -> El {
    let resolved = resolve_theme(&s.spec);
    let ds = Ds::from_resolved(&resolved);
    let t = ds.tokens;
    cx.reduced_motion(true);

    let body = match s.scene {
        SceneKind::ControlsMatrix => render_controls_matrix(s, ds),
        SceneKind::ComponentGallery => render_component_gallery(s, ds),
        SceneKind::OverlaysAndFocus | SceneKind::PopoverAndMenu => render_overlays_and_focus(s, ds),
        SceneKind::DataAndDiff => render_data_and_diff(s, ds),
        SceneKind::VirtualSidebar => render_virtual_sidebar(s, ds),
    };

    col()
        .key("snap-root")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(12.0)
        .fill(t.surface.pane)
        .child(body)
}

fn render_controls_matrix(s: &SnapshotState, ds: Ds<'_>) -> El {
    let actions = row()
        .key("ctrl-actions")
        .w_full()
        .items_center()
        .gap(8.0)
        .child(
            Button::new("cm-primary", "Save")
                .primary()
                .icon(IconId::Check)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Button::new("cm-secondary", "Duplicate")
                .icon(IconId::Copy)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Button::new("cm-ghost", "Cancel")
                .ghost()
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Button::new("cm-danger", "Delete")
                .danger()
                .availability(Availability::Blocked("Owner only"))
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            IconButton::new("cm-icon", IconId::Settings, "Settings")
                .size(ControlSize::Sm)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Toggle::new("cm-toggle", "Pin", true)
                .icon(IconId::Pin)
                .size(ControlSize::Sm)
                .build(ds, |_: &mut SnapshotState| {}),
        );

    let choices = row()
        .key("ctrl-choices")
        .w_full()
        .items_center()
        .gap(12.0)
        .child(
            Switch::new("cm-switch", "Live preview", true)
                .show_label(true)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Checkbox::new("cm-check", "Code ligatures", true).build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            SegmentedControl::new(
                "cm-seg",
                "Density",
                vec![
                    SegmentItem::new("comfy", "Comfortable"),
                    SegmentItem::new("compact", "Compact"),
                    SegmentItem::new("tight", "Tight"),
                ],
                match s.spec.density {
                    Density::Comfortable => 0,
                    Density::Compact => 1,
                    Density::Tight => 2,
                },
            )
            .build(ds, |_: &mut SnapshotState, _| {}),
        )
        // Use ASCII shortcut text so golden scenes stay 100% on bundled WOFF2 fonts: Rune's
        // `Route::Keyboard` routes `⌘` to Apple's `.SF NS` system font on macOS ahead of `Geist`.
        .child(Keycap::new("Ctrl+K").aria_label("Command K").build(ds));

    let inputs = row()
        .key("ctrl-inputs")
        .w_full()
        .gap(12.0)
        .child(
            col().grow(1.0).min_w(0.0).child(
                TextField::new("cm-field", &s.field)
                    .label("Workspace")
                    .placeholder("name")
                    .description("Displayed in the window bar")
                    .build(ds, |st: &mut SnapshotState| &mut st.field),
            ),
        )
        .child(
            col().grow(1.0).min_w(0.0).child(
                SearchField::new("cm-search", &s.search)
                    .placeholder("Filter tokens")
                    .build(
                        ds,
                        |st: &mut SnapshotState| &mut st.search,
                        Some(Box::new(|st: &mut SnapshotState| {
                            st.search = TextEdit::new("");
                        })),
                    ),
            ),
        );

    let status_strip = row()
        .key("ctrl-status")
        .w_full()
        .items_center()
        .gap(8.0)
        .child(StatusDot::new(BadgeTone::Ok).label("Online").build(ds))
        .child(Badge::new("Ready").tone(BadgeTone::Ok).build(ds))
        .child(Badge::new("2").tone(BadgeTone::Warn).solid(true).build(ds))
        .child(
            TagChip::new("cm-tag", "pocket-neutral")
                .icon(IconId::Palette)
                .accent(true)
                .build(ds),
        );

    let telemetry = row()
        .key("ctrl-metrics")
        .w_full()
        .gap(10.0)
        .child(
            col().grow(1.0).min_w(0.0).child(
                MetricTile::new("Frame p95", "4.8 ms")
                    .key("cm-metric-1")
                    .delta("120Hz", MetricTone::Ok)
                    .icon(IconId::Gauge)
                    .build(ds),
            ),
        )
        .child(
            col().grow(1.0).min_w(0.0).child(
                MetricTile::new("Contrast", "11.2:1")
                    .key("cm-metric-2")
                    .tone(MetricTone::Accent)
                    .caption("WCAG AAA body ink")
                    .build(ds),
            ),
        );

    let progress = ProgressBar::determinate("Context window", 0.64)
        .key("cm-progress")
        .tone(ProgressTone::Accent)
        .show_header(true)
        .build(ds);

    let banner = Banner::new("Theme API 1 verified")
        .key("cm-banner")
        .description("108 canonical CSS tokens mapped cleanly.")
        .tone(BannerTone::Info)
        .build(ds);

    col()
        .w_full()
        .gap(12.0)
        .child(actions)
        .child(choices)
        .child(inputs)
        .child(status_strip)
        .child(
            Card::new()
                .key("cm-card")
                .tone(CardTone::Raised)
                .build(ds, col().gap(10.0).child(telemetry).child(progress)),
        )
        .child(banner)
}

fn render_component_gallery(s: &SnapshotState, ds: Ds<'_>) -> El {
    let t = ds.tokens;
    let narrow = s.viewport_w < 700.0;

    // 1. All button variants & availability states (Enabled, Disabled, Blocked, Busy, DangerSoft, trailing icon).
    let buttons = row()
        .key("gal-buttons")
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(8.0)
        .child(
            Button::new("gal-primary", "Apply")
                .primary()
                .icon(IconId::Check)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Button::new("gal-secondary", "Inspect")
                .trailing_icon(IconId::ArrowUpRight)
                .tooltip("Open details")
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Button::new("gal-danger-soft", "Discard")
                .danger_soft()
                .size(ControlSize::Sm)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Button::new("gal-disabled", "Disabled")
                .availability(Availability::Disabled)
                .size(ControlSize::Sm)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Button::new("gal-blocked", "Deploy")
                .primary()
                .availability(Availability::Blocked("Viewer role cannot deploy"))
                .size(ControlSize::Sm)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Button::new("gal-busy", "Syncing")
                .availability(Availability::Busy)
                .size(ControlSize::Sm)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            IconButton::new("gal-upload", IconId::Upload, "Upload")
                .size(ControlSize::Sm)
                .tooltip("Upload artifact")
                .build(ds, |_: &mut SnapshotState| {}),
        );

    // 2. Choice states: Toggle (on/off), Switch (on/off + decorative track), Checkbox (checked/unchecked/indeterminate).
    let choices = row()
        .key("gal-choices")
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(10.0)
        .child(
            Toggle::new("gal-tog-on", "Pinned", true)
                .size(ControlSize::Sm)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Toggle::new("gal-tog-off", "Muted", false)
                .size(ControlSize::Sm)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Switch::new("gal-sw-on", "Auto-scroll", true)
                .show_label(true)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Switch::new("gal-sw-off", "Sound", false)
                .show_label(true)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(
            Checkbox::new("gal-chk-indet", "Select all", false)
                .indeterminate(true)
                .build(ds, |_: &mut SnapshotState| {}),
        )
        .child(Switch::track_visual(t, true, true))
        .child(Checkbox::indicator_visual(t, true, false));

    // 3. Inputs: valid, invalid/error, empty search, textarea (stacks vertically on narrow viewports).
    let field_invalid = TextField::new("gal-err-field", &s.invalid_field)
        .label("API slug")
        .error("Must contain only lowercase letters and hyphens")
        .build(ds, |st: &mut SnapshotState| &mut st.invalid_field);
    let search_empty = SearchField::new("gal-search-empty", &s.empty_search)
        .placeholder("Search models…")
        .build(ds, |st: &mut SnapshotState| &mut st.empty_search, None);
    let area = TextArea::new("gal-notes", &s.notes)
        .label("Release notes")
        .min_height(56.0)
        .max_height(88.0)
        .build(ds, |st: &mut SnapshotState| &mut st.notes);

    let inputs = if narrow {
        col()
            .key("gal-inputs")
            .w_full()
            .gap(8.0)
            .child(field_invalid)
            .child(search_empty)
            .child(area)
    } else {
        row()
            .key("gal-inputs")
            .w_full()
            .gap(10.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(8.0)
                    .child(field_invalid)
                    .child(search_empty),
            )
            .child(col().grow(1.0).min_w(0.0).child(area))
    };

    // 4. Semantic badges, removable chip, progress indeterminate, well with omission footer, banners, empty state.
    let badges = row()
        .key("gal-badges")
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(6.0)
        .child(Badge::new("Neutral").key("gal-b-neu").build(ds))
        .child(
            Badge::new("Accent")
                .key("gal-b-acc")
                .icon(IconId::Sparkle)
                .tone(BadgeTone::Accent)
                .build(ds),
        )
        .child(
            Badge::new("Link")
                .key("gal-b-link")
                .icon(IconId::External)
                .tone(BadgeTone::Link)
                .build(ds),
        )
        .child(Badge::new("Ok").tone(BadgeTone::Ok).solid(true).build(ds))
        .child(Badge::new("Warn").tone(BadgeTone::Warn).build(ds))
        .child(Badge::new("Err").tone(BadgeTone::Err).solid(true).build(ds))
        .child(Badge::new("Spark").tone(BadgeTone::Spark).build(ds))
        .child(
            TagChip::new("gal-chip-rm", "feat/neon")
                .icon(IconId::Branch)
                .accent(true)
                .build_removable(ds, |_: &mut SnapshotState| {}),
        );

    let well = Well::new()
        .key("gal-well")
        .title("cargo test")
        .radius(t.radius.row)
        .omission_footer(18, "lines")
        .build(
            ds,
            text("test result: ok. 38 passed; 0 failed")
                .font(ds.ty.metadata)
                .color(t.status.ok),
        );

    let indet_progress = ProgressBar::indeterminate("Indexing workspace")
        .key("gal-progress-indet")
        .tone(ProgressTone::Warn)
        .show_header(true)
        .build(ds);

    let banners = col()
        .key("gal-banners")
        .w_full()
        .gap(6.0)
        .child(
            Banner::new("Build succeeded")
                .key("gal-ban-ok")
                .tone(BannerTone::Ok)
                .build(ds),
        )
        .child(
            Banner::new("Rate limit approaching")
                .key("gal-ban-warn")
                .tone(BannerTone::Warn)
                .build(ds),
        );

    let empty = EmptyState::new(
        IconId::Search,
        "No matching sessions",
        "Adjust the filter or start a new session.",
    )
    .key("gal-empty")
    .build(ds);

    let lower = if narrow {
        col()
            .w_full()
            .gap(8.0)
            .child(well)
            .child(indet_progress)
            .child(banners)
            .child(empty)
    } else {
        row()
            .w_full()
            .gap(10.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(8.0)
                    .child(well)
                    .child(indet_progress)
                    .child(banners),
            )
            .child(
                Card::new()
                    .key("gal-empty-card")
                    .build(ds, empty)
                    .grow(1.0)
                    .min_w(0.0),
            )
    };

    col()
        .w_full()
        .gap(10.0)
        .child(buttons)
        .child(choices)
        .child(inputs)
        .child(badges)
        .child(lower)
}

fn render_overlays_and_focus(s: &SnapshotState, ds: Ds<'_>) -> El {
    let t = ds.tokens;
    let mut layer = Vec::new();

    let trigger = Button::new("ov-menu-trigger", "Actions")
        .trailing_icon(IconId::ChevronDown)
        .size(ControlSize::Sm)
        .build(ds, |st: &mut SnapshotState| {
            st.popover_open = !st.popover_open;
        });

    let menu_items = vec![
        MenuItem::new("copy", "Copy link")
            .icon(IconId::Copy)
            .shortcut("Ctrl C"),
        MenuItem::new("branch", "Fork session").icon(IconId::Branch),
        MenuItem::new("locked", "Admin action")
            .icon(IconId::Shield)
            .disabled(true),
        MenuItem::new("delete", "Delete")
            .icon(IconId::Trash)
            .danger(true),
    ];
    let anchored_menu = ContextMenu::new("ov-ctx", "Session actions", menu_items).build_anchored(
        ds,
        trigger,
        s.popover_open && !s.modal_open,
        &mut layer,
        |_: &mut SnapshotState, _| {},
        |st: &mut SnapshotState| st.popover_open = false,
    );

    let pop_trigger = Button::new("ov-pop-trigger", "Quick info")
        .ghost()
        .size(ControlSize::Sm)
        .build(ds, |_: &mut SnapshotState| {});
    let anchored_pop = Popover::new("ov-pop", "Quick info", false).build(
        ds,
        pop_trigger,
        text("Details").font(ds.ty.small).color(t.ink.muted),
        &mut layer,
        |_: &mut SnapshotState| {},
    );

    let toast_ok = Toast::new("ov-toast-ok", "Saved workspace layout")
        .detail("Applied across 2 panes")
        .tone(ToastTone::Ok)
        .build_dismissible(ds, |_: &mut SnapshotState| {});
    let toast_err = Toast::new("ov-toast-err", "Connection interrupted")
        .tone(ToastTone::Err)
        .from_top(true)
        .build(ds);

    let mut root = col()
        .w_full()
        .h_full()
        .gap(10.0)
        .child(
            row()
                .key("ov-triggers")
                .gap(8.0)
                .items_center()
                .child(anchored_menu)
                .child(anchored_pop),
        )
        .child(toast_ok)
        .child(toast_err)
        .children(layer);

    if s.modal_open {
        let header = sheet_header_with_actions(
            "ov-sheet",
            Some(IconId::Sliders),
            "Appearance & Motion",
            Some("Theme, density, and contrast invariants"),
            [Button::new("ov-sheet-reset", "Reset")
                .ghost()
                .size(ControlSize::Sm)
                .build(ds, |_: &mut SnapshotState| {})],
            ds,
            |st: &mut SnapshotState| st.modal_open = false,
        );
        let body = col()
            .key("ov-sheet-body")
            .w_full()
            .padding(16.0)
            .gap(8.0)
            .child(
                ListRow::new("ov-opt-0", "Claude Sonnet 4")
                    .subtitle("anthropic · 200k context")
                    .listbox_option(true)
                    .selected(true)
                    .build(ds, |_: &mut SnapshotState| {}),
            )
            .child(
                ListRow::new("ov-opt-1", "GPT-5")
                    .subtitle("openai · 128k context")
                    .listbox_option(true)
                    .selected(false)
                    .build(ds, |_: &mut SnapshotState| {}),
            );
        let footer = sheet_footer(ds)
            .child(
                Button::new("ov-sheet-cancel", "Cancel")
                    .ghost()
                    .build(ds, |st: &mut SnapshotState| st.modal_open = false),
            )
            .child(
                Button::new("ov-sheet-save", "Save changes")
                    .primary()
                    .build(ds, |st: &mut SnapshotState| st.modal_open = false),
            );
        root = root.child(
            ModalShell::new("ov-modal", "Appearance & Motion")
                .width(520.0)
                .max_height(460.0)
                .focus_return("ov-menu-trigger")
                .build(
                    ds,
                    col().w_full().child(header).child(body).child(footer),
                    |st: &mut SnapshotState| st.modal_open = false,
                ),
        );
    }

    root
}

fn render_data_and_diff(s: &SnapshotState, ds: Ds<'_>) -> El {
    let t = ds.tokens;
    let table = Table::new(
        "dd-table",
        "Token parity summary",
        vec![
            TableColumn::new("group", "Group").min_width(140.0),
            TableColumn::new("count", "Tokens")
                .align(TableAlign::Right)
                .width(96.0)
                .mono(true),
            TableColumn::new("status", "Parity")
                .align(TableAlign::Right)
                .width(104.0),
        ],
        vec![
            TableRow::new("r0", ["Surfaces & Ink", "22", "100%"]).selected(true),
            TableRow::new("r1", ["Radii & Spacing", "23", "100%"]),
            TableRow::new("r2", ["Motion Curves", "15", "100%"]),
        ],
    )
    .build_selectable(ds, |_: &mut SnapshotState, _| {});

    let diff = DiffFrame::new(
        "dd-diff",
        "crates/pp-design/src/tokens/scale.rs",
        vec![DiffHunk::new(
            "@@ -90,4 +90,5 @@ impl RadiusScale",
            vec![
                DiffLine::context(90, 90, "            row: 9.0,"),
                DiffLine::removed(91, "            window: 10.0,"),
                DiffLine::added(91, "            window: 14.0,"),
                DiffLine::added(92, "            window_tiled: 16.0,"),
                DiffLine::context(92, 93, "            sheet: 16.0,"),
            ],
        )],
    )
    .status(DiffFileStatus::Modified)
    .layout(DiffLayoutMode::Auto, s.viewport_w - 32.0)
    .build(ds);

    let well = Well::new().key("dd-well").title("theme.css").build(
        ds,
        text("--r-window: 14px; --r-sheet: 16px;")
            .font(ds.ty.metadata)
            .color(t.ink.body),
    );

    SectionCard::new("Design Data & Diff")
        .key("dd-section")
        .description("Structured table and adaptive Unified/Split diff frame")
        .build(ds, col().gap(10.0).child(table).child(diff).child(well))
}

fn render_virtual_sidebar(s: &SnapshotState, ds: Ds<'_>) -> El {
    let grouped = GroupedListIndex::from_groups([(250, true), (250, true)]);
    let sticky = grouped.sticky_header_indices().to_vec();
    let count = grouped.len();
    let g_key = grouped.clone();
    let g_row = grouped;
    let spec = s.spec.clone();

    VirtualList::new("vs-list", "Workspace sessions", count, 34.0)
        .height(520.0)
        .version(1)
        .overscan(0.5, 0.25)
        .sticky_headers(sticky)
        .build(
            ds,
            move |_: &SnapshotState, i| match g_key.get(i) {
                Some(VirtualEntry::Header { group }) => Cow::Owned(format!("vs-hdr-{group}")),
                Some(VirtualEntry::Item { group, item }) => {
                    Cow::Owned(format!("vs-row-{group}-{item}"))
                }
                None => Cow::Borrowed("vs-none"),
            },
            move |_: &SnapshotState, i| {
                let res = resolve_theme(&spec);
                let row_ds = Ds::from_resolved(&res);
                match g_row.get(i) {
                    Some(VirtualEntry::Header { group: 0 }) => {
                        StickyGroupHeader::new("vs-hdr-0", "Needs you")
                            .count(250)
                            .attention(true)
                            .build_collapsible(row_ds, true, |_: &mut SnapshotState| {})
                    }
                    Some(VirtualEntry::Header { group }) => {
                        StickyGroupHeader::new(format!("vs-hdr-{group}"), "Recent")
                            .count(250)
                            .build(row_ds)
                    }
                    Some(VirtualEntry::Item { group, item }) => ListRow::new(
                        format!("vs-row-{group}-{item}"),
                        format!("Session #{item:03}"),
                    )
                    .subtitle(if group == 0 {
                        "Approval waiting"
                    } else {
                        "pi-pocket · main"
                    })
                    .icon(IconId::Chat)
                    .selected(group == 0 && item == 0)
                    .current_page(group == 0 && item == 0)
                    .build(row_ds, |_: &mut SnapshotState| {}),
                    None => rune::el(),
                }
            },
        )
}

fn capture_scene(
    scene: SceneKind,
    spec: ThemeSpec,
    viewport: (f32, f32),
    scale: f32,
) -> GoldenEntry {
    capture_scene_with_tabs(scene, spec, viewport, scale, 0)
}

fn capture_scene_with_tabs(
    scene: SceneKind,
    spec: ThemeSpec,
    viewport: (f32, f32),
    scale: f32,
    tab_steps: usize,
) -> GoldenEntry {
    let mut rt = new_bundled_only_runtime(scene, spec.clone(), viewport, scale);
    rt.frame(0.0);
    rt.frame(0.05);

    let mut clock = 0.05;
    for _ in 0..tab_steps {
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
    }
    let focused_key = if tab_steps > 0 {
        let key = rt
            .presented_focus_key()
            .expect("tab_steps > 0 must land keyboard focus on a keyed control")
            .to_string();
        Some(key)
    } else {
        None
    };

    // 1. Accessibility gate: 0 violations
    let issues = rt.a11y_audit();
    assert!(
        issues.is_empty(),
        "a11y_audit failed for {}/{:?}/{:?}: {issues:?}",
        scene.id(),
        spec.look,
        spec.density
    );

    // 2. CPU PaintKeep gate: 0 mismatches
    assert_eq!(
        rt.paint_keep_mismatches(),
        0,
        "paint_keep_mismatches > 0 for {}/{:?}/{:?}",
        scene.id(),
        spec.look,
        spec.density
    );

    // 3. No horizontal overflow & >= 24pt target floor on interactive roles
    for el in rt.elements() {
        if el.exiting {
            continue;
        }
        if let Some(ref key) = el.key {
            assert!(
                el.rect[0] + el.rect[2] <= viewport.0 + 1.5,
                "horizontal overflow on `{key}` in {}/{:?}/{:?}: rect={:?}, viewport_w={}",
                scene.id(),
                spec.look,
                spec.density,
                el.rect,
                viewport.0
            );
        }
        if matches!(
            el.role,
            "button"
                | "checkbox"
                | "switch"
                | "radio"
                | "textbox"
                | "searchbox"
                | "menuitem"
                | "option"
        ) && !el.disabled
        {
            assert!(
                el.rect[2] >= MIN_HIT_TARGET - 0.1 && el.rect[3] >= MIN_HIT_TARGET - 0.1,
                "SmallTarget violation on {:?} ({:?}) in {}/{:?}/{:?}: rect={:?}",
                el.key,
                el.role,
                scene.id(),
                spec.look,
                spec.density,
                el.rect
            );
        }
    }

    // 4. Isolated deterministic scaled paint stream (and hard zero-backdrop-blur invariant)
    let paint = rt
        .paint_at_scale(scale)
        .expect("paint_at_scale must succeed");
    assert!(
        paint.backdrop_filters.is_empty(),
        "pp-design forbids backdrop_blur (found {} filters in {})",
        paint.backdrop_filters.len(),
        scene.id()
    );
    assert!(
        !paint.instances.is_empty(),
        "painted frame must not be empty"
    );

    let (structure_hash, keyed_elements) = hash_element_tree(&rt);
    let paint_hash = hash_scaled_paint(&paint);
    let kind_counts = count_kinds(&paint);
    assert_eq!(
        kind_counts.values().sum::<usize>(),
        paint.instances.len(),
        "per-kind counts must partition all paint instances"
    );
    let tokens = resolve_theme(&spec).tokens;

    GoldenEntry {
        viewport: [viewport.0 as u32, viewport.1 as u32],
        scale_x100: (scale * 100.0).round() as u32,
        paint_size: [paint.size.0, paint.size.1],
        keyed_elements,
        instance_count: paint.instances.len(),
        kind_counts,
        structure_hash,
        paint_hash,
        focused_key,
        surface_pane: format!("#{:06x}", to_srgb_u32(tokens.surface.pane)),
        ink_text: format!("#{:06x}", to_srgb_u32(tokens.ink.text)),
        accent_fill: format!("#{:06x}", to_srgb_u32(tokens.accent.fill)),
    }
}

#[test]
fn golden_matrix_matches_manifest_across_looks_densities_and_scales() {
    let themes: [(&str, ThemeSpec); 3] = [
        ("pocket-dark", ThemeSpec::pocket_dark()),
        ("pocket-light", ThemeSpec::pocket_light()),
        ("lantern", ThemeSpec::lantern()),
    ];

    let mut entries = BTreeMap::new();

    // 1. Controls matrix across all 3 themes × 3 densities at 1024×768 @ 1x
    for (theme_id, base_spec) in &themes {
        for &density in Density::ALL {
            let key = format!("controls_matrix/{theme_id}/{}/1024x768@1x", density.id());
            entries.insert(
                key,
                capture_scene(
                    SceneKind::ControlsMatrix,
                    base_spec.clone().with_density(density),
                    (1024.0, 768.0),
                    1.0,
                ),
            );
        }
    }

    // 2. Data & Diff across all 3 themes at Split width (1024×768 @ 1x) and Unified narrow width (720×720 @ 2x HiDPI)
    for (theme_id, base_spec) in &themes {
        entries.insert(
            format!("data_and_diff/{theme_id}/comfortable/1024x768@1x"),
            capture_scene(
                SceneKind::DataAndDiff,
                base_spec.clone(),
                (1024.0, 768.0),
                1.0,
            ),
        );
        entries.insert(
            format!("data_and_diff/{theme_id}/compact/720x720@2x"),
            capture_scene(
                SceneKind::DataAndDiff,
                base_spec.clone().with_density(Density::Compact),
                (720.0, 720.0),
                2.0,
            ),
        );
    }

    // 3. Virtualized 502-row sticky-header sidebar across all 3 themes × narrow/wide & densities
    for (theme_id, base_spec) in &themes {
        for (density, viewport, tag) in [
            (
                Density::Comfortable,
                (360.0, 560.0),
                "comfortable/360x560@1x",
            ),
            (Density::Compact, (320.0, 560.0), "compact/320x560@1x"),
            (Density::Tight, (520.0, 560.0), "tight/520x560@1x"),
        ] {
            let entry = capture_scene(
                SceneKind::VirtualSidebar,
                base_spec.clone().with_density(density),
                viewport,
                1.0,
            );
            assert!(
                entry.keyed_elements < 60,
                "virtual_sidebar mounted too many keyed nodes ({}) out of 502 entries",
                entry.keyed_elements
            );
            entries.insert(format!("virtual_sidebar/{theme_id}/{tag}"), entry);
        }
    }

    // 4. Full component gallery (interactive states, availability, inputs, badges, banners, wells,
    //    empty state) across all 3 themes × 3 densities at wide (1280×840) and narrow (480×960) widths,
    //    plus keyboard focus ring capture on Pocket Dark & Pocket Light.
    for (theme_id, base_spec) in &themes {
        for &density in Density::ALL {
            entries.insert(
                format!("component_gallery/{theme_id}/{}/1280x840@1x", density.id()),
                capture_scene(
                    SceneKind::ComponentGallery,
                    base_spec.clone().with_density(density),
                    (1280.0, 840.0),
                    1.0,
                ),
            );
        }
        entries.insert(
            format!("component_gallery/{theme_id}/tight/480x960@1x"),
            capture_scene(
                SceneKind::ComponentGallery,
                base_spec.clone().with_density(Density::Tight),
                (480.0, 960.0),
                1.0,
            ),
        );
        entries.insert(
            format!("component_gallery/{theme_id}/comfortable/1280x840@1x/focused"),
            capture_scene_with_tabs(
                SceneKind::ComponentGallery,
                base_spec.clone(),
                (1280.0, 840.0),
                1.0,
                1,
            ),
        );
    }

    // 5. Overlays, sheets, toasts, and keyboard focus inside modal across all 3 themes at narrow & wide widths.
    for (theme_id, base_spec) in &themes {
        entries.insert(
            format!("overlays_and_focus/{theme_id}/comfortable/1120x760@1x/focused"),
            capture_scene_with_tabs(
                SceneKind::OverlaysAndFocus,
                base_spec.clone(),
                (1120.0, 760.0),
                1.0,
                1,
            ),
        );
        entries.insert(
            format!("overlays_and_focus/{theme_id}/compact/560x680@1x/focused"),
            capture_scene_with_tabs(
                SceneKind::OverlaysAndFocus,
                base_spec.clone().with_density(Density::Compact),
                (560.0, 680.0),
                1.0,
                2,
            ),
        );
        entries.insert(
            format!("popover_and_menu/{theme_id}/comfortable/800x520@1x/focused"),
            capture_scene_with_tabs(
                SceneKind::PopoverAndMenu,
                base_spec.clone(),
                (800.0, 520.0),
                1.0,
                1,
            ),
        );
    }

    // Verify themes produce distinct visual outputs and densities produce distinct layout & paint hashes.
    let pd_comfy = &entries["controls_matrix/pocket-dark/comfortable/1024x768@1x"];
    let pl_comfy = &entries["controls_matrix/pocket-light/comfortable/1024x768@1x"];
    let ln_comfy = &entries["controls_matrix/lantern/comfortable/1024x768@1x"];
    let pd_compact = &entries["controls_matrix/pocket-dark/compact/1024x768@1x"];
    let pd_tight = &entries["controls_matrix/pocket-dark/tight/1024x768@1x"];

    assert_ne!(pd_comfy.paint_hash, pl_comfy.paint_hash);
    assert_ne!(pd_comfy.paint_hash, ln_comfy.paint_hash);
    assert_ne!(pl_comfy.paint_hash, ln_comfy.paint_hash);
    assert_ne!(pd_comfy.structure_hash, pd_compact.structure_hash);
    assert_ne!(pd_compact.structure_hash, pd_tight.structure_hash);
    assert_ne!(pd_comfy.paint_hash, pd_tight.paint_hash);

    // Verify keyboard focus visibly changes the painted frame (focus ring rendered) across all 3 themes.
    for theme_id in ["pocket-dark", "pocket-light", "lantern"] {
        let rest = &entries[&format!("component_gallery/{theme_id}/comfortable/1280x840@1x")];
        let focused =
            &entries[&format!("component_gallery/{theme_id}/comfortable/1280x840@1x/focused")];
        assert!(focused.focused_key.is_some(), "{theme_id} focused key");
        assert_ne!(
            rest.paint_hash, focused.paint_hash,
            "{theme_id}: keyboard focus ring must visibly alter the painted frame"
        );
        let narrow = &entries[&format!("component_gallery/{theme_id}/tight/480x960@1x")];
        assert_ne!(rest.structure_hash, narrow.structure_hash);
    }

    // Verify 2x HiDPI paint_at_scale doubles device pixels cleanly.
    let hidpi = &entries["data_and_diff/pocket-dark/compact/720x720@2x"];
    assert_eq!(hidpi.paint_size, [1440, 1440]);

    let actual = GoldenManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        entries,
    };

    let path = manifest_path();
    if std::env::var_os("PP_DESIGN_UPDATE_GOLDENS").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create goldens dir");
        }
        let json = serde_json::to_string_pretty(&actual).expect("serialize golden manifest");
        std::fs::write(&path, format!("{json}\n")).expect("write golden manifest");
        return;
    }

    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "missing golden manifest at {} ({e}); run with PP_DESIGN_UPDATE_GOLDENS=1",
            path.display()
        )
    });
    let expected: GoldenManifest =
        serde_json::from_str(&raw).expect("parse checked-in golden manifest");

    assert_eq!(actual.schema_version, expected.schema_version);
    assert_eq!(
        actual.entries.keys().collect::<Vec<_>>(),
        expected.entries.keys().collect::<Vec<_>>(),
        "golden manifest scene keys drifted"
    );
    for (k, actual_entry) in &actual.entries {
        let expected_entry = &expected.entries[k];
        assert_eq!(
            actual_entry, expected_entry,
            "golden snapshot mismatch for `{k}` (re-run with PP_DESIGN_UPDATE_GOLDENS=1 if intentional)"
        );
    }
}

fn capture_raw_paint(
    scene: SceneKind,
    spec: ThemeSpec,
    viewport: (f32, f32),
    scale: f32,
) -> ScaledPaint {
    let mut rt = new_bundled_only_runtime(scene, spec, viewport, scale);
    rt.frame(0.0);
    rt.frame(0.05);
    rt.paint_at_scale(scale)
        .expect("paint_at_scale must succeed")
}

fn synthetic_instance(kind: Kind) -> Instance {
    Instance {
        rect: [16.0, 24.0, 120.0, 40.0],
        // A positive glyph `radii[3]` selects Rune's outline path; keep synthetic glyphs at
        // zero radii so filtered-atlas `uv.zw` checks exercise the intended atlas sampling path.
        radii: if kind == Kind::Glyph {
            [0.0; 4]
        } else {
            [6.0, 6.0, 6.0, 6.0]
        },
        fill: [0.2, 0.4, 0.8, 1.0],
        border: [0.1, 0.2, 0.3, 1.0],
        params: [1.0, kind.as_f32(), 0.5, 1.0],
        uv: [0.5, 0.25, 32.0, 32.0],
        clip: [0.0, 0.0, 1280.0, 840.0],
        fade: [0, 0, 0, 0],
    }
}

fn attach_synthetic_element_shader(paint: &mut ScaledPaint) -> (usize, usize) {
    let layer_idx = paint.instances.len();
    let mut textures = [ElementShaderTexture::default(); MAX_SHADER_TEXTURES];
    textures[0] = ElementShaderTexture {
        page: Some(0),
        atlas_uv: [32.0, 48.0, 64.0, 40.0],
        place_rect: [4.0, 6.0, 120.0, 60.0],
        size: [128.0, 80.0],
        flags: 1,
        content_tag: (101, 7),
    };
    let mut params = [[0.0; 4]; 16];
    params[0] = [0.25, 0.5, 0.75, 1.0];
    let draw = ElementShaderDraw::new(
        layer_idx as u32,
        ShaderSpec::new("@fragment fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> { return rune_sample(in.uv); }"),
        [120.0, 60.0],
        [16.0, 24.0, 240.0, 120.0],
        2.0,
        1.25,
        params,
        4,
    )
    .with_pending(ShaderPending::Unshaded)
    .with_textures(textures);
    let mut layer = Instance::begin_layer(
        [16.0, 24.0, 240.0, 120.0],
        [0.0, 0.0, 1280.0, 840.0],
        Default::default(),
    );
    layer.params[3] = LAYER_SHADER_PARAM;
    layer.uv = pack_u64_f32(draw.state_hash);
    paint.instances.push(layer);
    paint.instances.push(Instance::end_layer());
    let shader_idx = paint.element_shaders.len();
    paint.element_shaders.push(draw);
    (layer_idx, shader_idx)
}

#[test]
fn paint_digest_ignores_nonvisual_rasterizer_and_atlas_metadata() {
    let gallery = capture_raw_paint(
        SceneKind::ComponentGallery,
        ThemeSpec::lantern(),
        (1280.0, 840.0),
        1.0,
    );
    let overlays = capture_raw_paint(
        SceneKind::OverlaysAndFocus,
        ThemeSpec::pocket_dark(),
        (1120.0, 760.0),
        1.0,
    );

    let gallery_kinds = count_kinds(&gallery);
    let overlay_kinds = count_kinds(&overlays);
    assert!(
        gallery_kinds.get("glyph").copied().unwrap_or(0) > 100,
        "component gallery must contain real glyph instances"
    );
    assert!(
        gallery_kinds.get("rect").copied().unwrap_or(0) > 10,
        "component gallery must contain real rect instances"
    );
    assert!(
        gallery_kinds.get("layer").copied().unwrap_or(0) > 0,
        "component gallery must contain real layer instances"
    );
    assert!(
        overlay_kinds.get("shadow").copied().unwrap_or(0) > 0,
        "overlays scene must contain real shadow instances"
    );

    let baseline = hash_scaled_paint(&gallery);

    // 1. Glyph atlas packing origin (`uv.xy`) differences across parallel runs / platforms,
    //    preserving visible filtered mask dimensions `uv.zw`.
    let mut uv_mutated = gallery.clone();
    for (i, inst) in uv_mutated.instances.iter_mut().enumerate() {
        if inst.kind() == Some(Kind::Glyph) {
            inst.uv[0] = (i * 13 % 1024) as f32;
            inst.uv[1] = (i * 29 % 1024) as f32;
        }
    }
    assert_eq!(
        hash_scaled_paint(&uv_mutated),
        baseline,
        "glyph atlas origin uv.xy allocation order must not affect paint_hash"
    );

    // Also verify filtered glyph (`uv[2] > 0.0`) atlas origin (`uv.xy`) and page (`params[2]`)
    // invariance while keeping its visible mask dimensions `uv.zw` intact.
    let mut with_filtered_glyph = gallery.clone();
    let mut filtered_glyph = synthetic_instance(Kind::Glyph);
    filtered_glyph.radii = [0.0; 4];
    filtered_glyph.uv = [12.0, 24.0, 18.0, 18.0];
    filtered_glyph.params = [0.0, Kind::Glyph.as_f32(), 0.0, 1.0];
    with_filtered_glyph.instances.push(filtered_glyph);
    let filtered_base = hash_scaled_paint(&with_filtered_glyph);
    let mut filtered_repacked = with_filtered_glyph.clone();
    let fg = filtered_repacked.instances.last_mut().unwrap();
    fg.uv[0] = 512.0; // atlas slot x
    fg.uv[1] = 768.0; // atlas slot y
    fg.params[2] = 3.0; // atlas overflow page
    assert_eq!(
        hash_scaled_paint(&filtered_repacked),
        filtered_base,
        "filtered glyph atlas origin uv.xy and page params[2] must not affect paint_hash"
    );

    // 2. Glyph atlas overflow page indices (`params[2]`).
    let mut page_mutated = gallery.clone();
    for (i, inst) in page_mutated.instances.iter_mut().enumerate() {
        if inst.kind() == Some(Kind::Glyph) {
            inst.params[2] = ((i % 4) + 1) as f32;
        }
    }
    assert_eq!(
        hash_scaled_paint(&page_mutated),
        baseline,
        "glyph atlas page index must not affect paint_hash"
    );

    // 3. Platform-specific coverage gamma exponents (`params[3]`: macOS 1.0, Linux 0.83..1.02,
    //    Windows 0.45..1.12).
    let mut gamma_mutated = gallery.clone();
    for (i, inst) in gamma_mutated.instances.iter_mut().enumerate() {
        if inst.kind() == Some(Kind::Glyph) {
            inst.params[3] = [1.0, 0.83, 1.02, 0.45, 1.12][i % 5];
        }
    }
    assert_eq!(
        hash_scaled_paint(&gamma_mutated),
        baseline,
        "platform text coverage exponent must not affect paint_hash"
    );

    // 4. Windfoil outline-store metadata in `border` (`[record, hint, radius, coverage]`) and
    //    rasterizer-mode flags in `radii` (atlas LCD flag vs outline `[pen, scale, zoom]`).
    let mut outline_mutated = gallery.clone();
    for (i, inst) in outline_mutated.instances.iter_mut().enumerate() {
        if inst.kind() == Some(Kind::Glyph) {
            inst.border = [(i as f32) + 7.0, (i % 3) as f32, 0.375, 2.0];
            inst.radii = if i % 2 == 0 {
                [1.0, 0.0, 0.0, 0.0] // atlas LCD flag
            } else {
                [inst.rect[0] + 0.25, inst.rect[1] + 9.0, 0.015625, 1.0] // outline mode
            };
        }
    }
    assert_eq!(
        hash_scaled_paint(&outline_mutated),
        baseline,
        "glyph outline-record border and LCD/outline radii metadata must not affect paint_hash"
    );

    // 5. Combined nonvisual glyph metadata + sub-quantization float noise + `-0.0` sign
    //    (preserving visible `Kind::Layer` `radii` cutouts; only `El::cache()` `params[3] == 1.0`
    //    carries internal `node_id`/`sig` in `radii`/`uv`).
    let mut combined = gallery.clone();
    for (i, inst) in combined.instances.iter_mut().enumerate() {
        match inst.kind() {
            Some(Kind::Glyph) => {
                inst.uv[0] = (i * 17 % 2048) as f32;
                inst.uv[1] = (i * 31 % 2048) as f32;
                inst.border = [(i as f32) * 3.0, 1.0, 0.25, 0.0];
                inst.radii = [1.0, 0.0, 0.0, 0.0];
                inst.params[2] = 2.0;
                inst.params[3] = 0.62;
                if inst.params[0] == 0.0 {
                    inst.params[0] = -0.0;
                }
                inst.rect[0] += 0.05;
                inst.fill[0] += 0.0002;
            }
            Some(Kind::Layer) if inst.params[3].to_bits() == LAYER_CACHE_PARAM.to_bits() => {
                // `El::cache()` stores internal `pack_u64_f32(node_id)` in `radii` and
                // `pack_u64_f32(cache_sig)` in `uv`.
                inst.radii = pack_u64_f32(0xDEAD_BEEF_0000_0001 + i as u64);
                inst.uv = pack_u64_f32(0xCAFE_BABE_0000_0002 + i as u64);
            }
            Some(Kind::Layer) if inst.params[3] == 0.0 => {
                // Plain layers ignore unused `fill[0..3]` and `uv[0..2]`; `radii` is a visible
                // cutout hole and is intentionally NOT mutated here.
                inst.fill[0] = 0.77;
                inst.fill[1] = 0.33;
                inst.fill[2] = 0.11;
                inst.uv[0] = 999.0;
                inst.uv[1] = 888.0;
            }
            Some(Kind::LayerEnd) => {
                // Zeroed sentinel payload fields on `LayerEnd` are never read.
                inst.rect = [1.0, 2.0, 3.0, 4.0];
                inst.fill = [0.5, 0.5, 0.5, 0.5];
            }
            _ => {}
        }
    }
    assert_eq!(
        hash_scaled_paint(&combined),
        baseline,
        "combined nonvisual glyph/cache-layer metadata and sub-quantization noise must not affect paint_hash"
    );

    // 6. Cached layer (`params[3] == 1.0`, `El::cache()`) internal `radii`/`uv` invariance.
    let mut with_cache_layer = gallery.clone();
    let mut cache_layer = Instance::begin_layer(
        [0.0, 0.0, 200.0, 100.0],
        [0.0, 0.0, 200.0, 100.0],
        Default::default(),
    );
    cache_layer.params[3] = LAYER_CACHE_PARAM;
    cache_layer.radii = pack_u64_f32(42);
    cache_layer.uv = pack_u64_f32(0x1111_2222);
    with_cache_layer.instances.push(cache_layer);
    with_cache_layer.instances.push(Instance::end_layer());
    let cache_base = hash_scaled_paint(&with_cache_layer);
    let mut cache_rekeyed = with_cache_layer.clone();
    let idx = cache_rekeyed.instances.len() - 2;
    cache_rekeyed.instances[idx].radii = pack_u64_f32(9999);
    cache_rekeyed.instances[idx].uv = pack_u64_f32(0x9999_8888);
    assert_eq!(
        hash_scaled_paint(&cache_rekeyed),
        cache_base,
        "cached layer internal node_id (radii) and signature (uv) must not affect paint_hash"
    );

    // 7. Image atlas origin (`uv[0..2]`) and page index (`params[0]`) invariance while preserving
    //    source texel dimensions (`uv[2..4]`).
    let mut with_img = gallery.clone();
    with_img.instances.push(synthetic_instance(Kind::Image));
    let img_base = hash_scaled_paint(&with_img);
    let mut with_img_repacked = with_img.clone();
    let img_last = with_img_repacked.instances.last_mut().unwrap();
    img_last.uv[0] = 512.0; // atlas slot x
    img_last.uv[1] = 256.0; // atlas slot y
    img_last.params[0] = 3.0; // image atlas page
    assert_eq!(
        hash_scaled_paint(&with_img_repacked),
        img_base,
        "image atlas origin uv.xy and page index params[0] must not affect paint_hash"
    );

    // 8. Unused fields on `Kind::Shadow` (`border`, `params[0]`, `params[3]`, `uv.xyw` when
    //    `uv[2] == 0.0`) remain ignored.
    let shadow_base = hash_scaled_paint(&overlays);
    let mut shadow_unused = overlays.clone();
    for inst in &mut shadow_unused.instances {
        if inst.kind() == Some(Kind::Shadow) && inst.uv[2] == 0.0 {
            inst.border = [0.9, 0.8, 0.7, 0.6];
            inst.params[0] = 42.0;
            inst.params[3] = 0.25;
            inst.uv = [12.0, 34.0, 0.0, 56.0];
        }
    }
    assert_eq!(
        hash_scaled_paint(&shadow_unused),
        shadow_base,
        "unused fields on plain Kind::Shadow must not affect paint_hash"
    );

    // 9. Element shader nonvisual atlas/residency metadata (`tex.page` index, `tex.atlas_uv.xy`
    //    origin, `tex.content_tag` process-global pixel id / upload rev, `sh.state_hash`, and
    //    the `LAYER_SHADER_PARAM` marker's `uv`) must not affect paint_hash.
    let mut with_shader = gallery.clone();
    let (sh_layer_idx, sh_idx) = attach_synthetic_element_shader(&mut with_shader);
    let shader_base = hash_scaled_paint(&with_shader);
    let mut shader_repacked = with_shader.clone();
    {
        let sh = &mut shader_repacked.element_shaders[sh_idx];
        sh.textures[0].page = Some(4);
        sh.textures[0].atlas_uv[0] = 640.0;
        sh.textures[0].atlas_uv[1] = 320.0;
        sh.textures[0].content_tag = (999_999, 42);
        sh.state_hash ^= 0xDEAD_BEEF_CAFE_BABE;
    }
    shader_repacked.instances[sh_layer_idx].uv = pack_u64_f32(0x1357_9BDF_2468_ACE0);
    assert_eq!(
        hash_scaled_paint(&shader_repacked),
        shader_base,
        "element shader atlas page, atlas_uv.xy origin, content_tag, and state_hash must not affect paint_hash"
    );
}

#[test]
fn paint_digest_detects_visible_visual_regressions() {
    let gallery = capture_raw_paint(
        SceneKind::ComponentGallery,
        ThemeSpec::lantern(),
        (1280.0, 840.0),
        1.0,
    );
    let base_gallery = hash_scaled_paint(&gallery);
    let mut tested_kinds: BTreeSet<u8> = BTreeSet::new();

    let rect_idx = gallery
        .instances
        .iter()
        .position(|i| i.kind() == Some(Kind::Rect))
        .expect("real Rect instance");
    let glyph_idx = gallery
        .instances
        .iter()
        .position(|i| i.kind() == Some(Kind::Glyph))
        .expect("real Glyph instance");
    let layer_idx = gallery
        .instances
        .iter()
        .position(|i| i.kind() == Some(Kind::Layer))
        .expect("real Layer instance");
    let layer_end_idx = gallery
        .instances
        .iter()
        .position(|i| i.kind() == Some(Kind::LayerEnd))
        .expect("real LayerEnd instance");

    let assert_mutates = |label: &str, f: &dyn Fn(&mut ScaledPaint)| {
        let mut mutated = gallery.clone();
        f(&mut mutated);
        assert_ne!(
            hash_scaled_paint(&mutated),
            base_gallery,
            "visible mutation `{label}` must change paint_hash"
        );
    };

    // 1. Kind::Rect (real instance) — geometry, radii, fill, border, width, edge softness
    //    `params[2]`, opacity `params[3]`, slant `uv`, band window `uv`, per-side border `uv`,
    //    clip, rounded clip fade word.
    tested_kinds.insert(Kind::Rect.as_u8());
    assert_mutates("rect position x +1px", &|p| {
        p.instances[rect_idx].rect[0] += 1.0
    });
    assert_mutates("rect size w +1px", &|p| {
        p.instances[rect_idx].rect[2] += 1.0
    });
    assert_mutates("rect corner radius +1px", &|p| {
        p.instances[rect_idx].radii[0] += 1.0
    });
    assert_mutates("rect fill color shift", &|p| {
        p.instances[rect_idx].fill[0] = (p.instances[rect_idx].fill[0] + 0.02).min(1.0);
    });
    assert_mutates("rect border color shift", &|p| {
        p.instances[rect_idx].border[1] = (p.instances[rect_idx].border[1] + 0.05).min(1.0);
    });
    assert_mutates("rect border width +1px", &|p| {
        p.instances[rect_idx].params[0] += 1.0
    });
    assert_mutates("rect edge softness params[2]", &|p| {
        p.instances[rect_idx].params[2] += 1.5
    });
    assert_mutates("rect opacity params[3]", &|p| {
        p.instances[rect_idx].params[3] = 0.5
    });
    assert_mutates("rect slant uv", &|p| {
        p.instances[rect_idx].uv = [0.25, 0.0, 0.0, -1.0]
    });
    assert_mutates("rect band window uv", &|p| {
        p.instances[rect_idx].uv = [0.0, 0.0, -40.0, 20.0]
    });
    assert_mutates("rect per-side border uv", &|p| {
        p.instances[rect_idx].uv = [2.0, 0.0, 0.0, 0.0]
    });
    assert_mutates("rect clip change", &|p| {
        p.instances[rect_idx].clip[2] -= 4.0
    });
    assert_mutates("rect rounded clip fade word", &|p| {
        p.instances[rect_idx].fade[3] ^= 1
    });

    // 2. Kind::Shadow (real instance in OverlaysAndFocus) — sigma, color/alpha, band window,
    //    AND positive-UV interior cutout hole (`uv[2] > 0.0`) + cutout corner radius `radii[3]`.
    tested_kinds.insert(Kind::Shadow.as_u8());
    let overlays = capture_raw_paint(
        SceneKind::OverlaysAndFocus,
        ThemeSpec::pocket_dark(),
        (1120.0, 760.0),
        1.0,
    );
    let base_overlays = hash_scaled_paint(&overlays);
    let shadow_idx = overlays
        .instances
        .iter()
        .position(|i| i.kind() == Some(Kind::Shadow))
        .expect("real Shadow instance");
    for (label, mutate) in [
        (
            "shadow sigma params[2]",
            (|i: &mut Instance| i.params[2] += 2.0) as fn(&mut Instance),
        ),
        (
            "shadow color/alpha fill[3]",
            (|i: &mut Instance| i.fill[3] *= 0.5) as fn(&mut Instance),
        ),
        (
            "shadow band window negative uv[2]",
            (|i: &mut Instance| i.uv = [0.0, 0.0, -64.0, 48.0]) as fn(&mut Instance),
        ),
        (
            "shadow positive-UV cutout hole enabled",
            (|i: &mut Instance| i.uv = [8.0, 8.0, 64.0, 32.0]) as fn(&mut Instance),
        ),
    ] {
        let mut mutated = overlays.clone();
        mutate(&mut mutated.instances[shadow_idx]);
        assert_ne!(
            hash_scaled_paint(&mutated),
            base_overlays,
            "visible mutation `{label}` must change paint_hash"
        );
    }
    // Mutating an existing positive-UV shadow cutout's position, size, and hole corner radius
    // (`radii[3]`) must each alter paint_hash.
    let mut with_shadow_cutout = overlays.clone();
    with_shadow_cutout.instances[shadow_idx].uv = [8.0, 8.0, 64.0, 32.0];
    with_shadow_cutout.instances[shadow_idx].radii = [10.0, 0.0, 0.0, 6.0];
    let cutout_base = hash_scaled_paint(&with_shadow_cutout);
    for (label, mutate) in [
        (
            "shadow positive-UV cutout x offset",
            (|i: &mut Instance| i.uv[0] += 2.0) as fn(&mut Instance),
        ),
        (
            "shadow positive-UV cutout width",
            (|i: &mut Instance| i.uv[2] += 4.0) as fn(&mut Instance),
        ),
        (
            "shadow positive-UV cutout corner radius radii[3]",
            (|i: &mut Instance| i.radii[3] += 2.0) as fn(&mut Instance),
        ),
    ] {
        let mut mutated = with_shadow_cutout.clone();
        mutate(&mut mutated.instances[shadow_idx]);
        assert_ne!(
            hash_scaled_paint(&mutated),
            cutout_base,
            "visible mutation `{label}` must change paint_hash"
        );
    }

    // 3. Kind::Glyph (real instance)
    tested_kinds.insert(Kind::Glyph.as_u8());
    assert_mutates("glyph position x +1px", &|p| {
        p.instances[glyph_idx].rect[0] += 1.0
    });
    assert_mutates("glyph position y +1px", &|p| {
        p.instances[glyph_idx].rect[1] += 1.0
    });
    assert_mutates("glyph width +1px", &|p| {
        p.instances[glyph_idx].rect[2] += 1.0
    });
    assert_mutates("glyph fill color", &|p| {
        let c = &mut p.instances[glyph_idx].fill[0];
        *c = if *c > 0.5 { *c - 0.05 } else { *c + 0.05 };
    });
    assert_mutates("glyph alpha", &|p| p.instances[glyph_idx].fill[3] = 0.75);
    assert_mutates("glyph rotation turn", &|p| {
        p.instances[glyph_idx].params[0] = 0.5
    });
    assert_mutates("glyph clip change", &|p| {
        p.instances[glyph_idx].clip[0] += 2.0
    });
    assert_mutates("glyph scroll fade word", &|p| {
        p.instances[glyph_idx].fade[0] ^= 1
    });
    // Filtered glyph mask dimensions `uv.zw` (`crates/rune-cpu-boot/src/raster/glyph.rs:120-126`,
    // `crates/rune-paint/shaders/shader.wgsl:751-756`): switching between unfiltered and filtered
    // mode, or mutating mask span width `uv[2]` or height `uv[3]`, must change paint_hash.
    assert_mutates("glyph filtered mask span enabled uv.zw", &|p| {
        let g = &mut p.instances[glyph_idx];
        if g.uv[2] > 0.0 {
            g.uv[2] += 2.0;
        } else {
            g.uv[2] = 18.0;
            g.uv[3] = 18.0;
        }
    });
    let mut with_filtered_glyph = gallery.clone();
    let mut filtered_glyph = synthetic_instance(Kind::Glyph);
    filtered_glyph.radii = [0.0; 4];
    filtered_glyph.params = [0.0, Kind::Glyph.as_f32(), 0.0, 1.0];
    filtered_glyph.uv = [12.0, 24.0, 18.0, 18.0];
    with_filtered_glyph.instances.push(filtered_glyph);
    let fg_idx = with_filtered_glyph.instances.len() - 1;
    let fg_base = hash_scaled_paint(&with_filtered_glyph);
    for (label, mutate) in [
        (
            "filtered glyph mask span width uv[2]",
            (|i: &mut Instance| i.uv[2] += 2.0) as fn(&mut Instance),
        ),
        (
            "filtered glyph mask span height uv[3]",
            (|i: &mut Instance| i.uv[3] += 2.0) as fn(&mut Instance),
        ),
        (
            "filtered glyph mask span disabled uv[2] -> 0.0",
            (|i: &mut Instance| i.uv[2] = 0.0) as fn(&mut Instance),
        ),
    ] {
        let mut mutated = with_filtered_glyph.clone();
        mutate(&mut mutated.instances[fg_idx]);
        assert_ne!(
            hash_scaled_paint(&mutated),
            fg_base,
            "visible mutation `{label}` must change paint_hash"
        );
    }

    // 4. Kind::Layer (real instance + plain cutout, affine, perspective, fade-stops, mask)
    tested_kinds.insert(Kind::Layer.as_u8());
    assert_mutates("layer opacity", &|p| p.instances[layer_idx].fill[3] = 0.5);
    assert_mutates("layer blur sigma", &|p| {
        p.instances[layer_idx].params[2] += 2.0
    });
    assert_mutates("layer blend/isolation flags", &|p| {
        p.instances[layer_idx].params[0] += 1.0
    });
    assert_mutates("layer cutout circle radii", &|p| {
        assert_ne!(
            p.instances[layer_idx].params[3].to_bits(),
            LAYER_CACHE_PARAM.to_bits(),
            "real gallery layer must be non-cache so radii is a cutout hole"
        );
        p.instances[layer_idx].radii = [40.0, 40.0, 12.0, 16.0];
    });
    assert_mutates("layer turned rotation border", &|p| {
        p.instances[layer_idx].border = [0.0, 0.25, 100.0, 100.0];
    });
    assert_mutates("layer scaled content size uv[2..4]", &|p| {
        p.instances[layer_idx].uv[2] = 64.0;
        p.instances[layer_idx].uv[3] = 32.0;
    });

    // Targeted Layer mode mutations: affine (`uv.xy` translation + `border` matrix + `radii`
    // cutout), perspective (`fill.rgb` projective coefficients + `uv.xy` + `border` + `radii`
    // cutout), fade-stops (`fill[0..2]`), and effect-backed mask layer (`uv` state hash).
    let base_layer = || {
        Instance::begin_layer(
            [10.0, 20.0, 180.0, 90.0],
            [0.0, 0.0, 1280.0, 840.0],
            Default::default(),
        )
    };
    let assert_inst_mutates = |label: &str, inst: Instance, mutate: fn(&mut Instance)| {
        let mut with_inst = gallery.clone();
        with_inst.instances.push(inst);
        if inst.kind() == Some(Kind::Layer) {
            with_inst.instances.push(Instance::end_layer());
        }
        let kind_base = hash_scaled_paint(&with_inst);
        let target_idx = if inst.kind() == Some(Kind::Layer) {
            with_inst.instances.len() - 2
        } else {
            with_inst.instances.len() - 1
        };
        let mut mutated = with_inst.clone();
        mutate(&mut mutated.instances[target_idx]);
        assert_ne!(
            hash_scaled_paint(&mutated),
            kind_base,
            "visible mutation `{label}` must change paint_hash"
        );
    };

    let affine_layer = base_layer().affine([1.0, 0.0, 0.0, 1.0, 12.0, 24.0]);
    assert!(affine_layer.is_affine_layer());
    assert_inst_mutates("affine layer translation tx uv[0]", affine_layer, |i| {
        i.uv[0] += 4.0
    });
    assert_inst_mutates("affine layer translation ty uv[1]", affine_layer, |i| {
        i.uv[1] += 4.0
    });
    assert_inst_mutates("affine layer linear matrix border[0]", affine_layer, |i| {
        i.border[0] = 1.25
    });
    assert_inst_mutates("affine layer cutout radii", affine_layer, |i| {
        i.radii = [50.0, 50.0, 10.0, 14.0]
    });

    let persp_layer =
        base_layer().perspective([1.0, 0.0, 12.0, 0.0, 1.0, 24.0, -0.0006, 0.0002, 1.0]);
    assert!(persp_layer.is_perspective_layer());
    assert_inst_mutates(
        "perspective layer coefficient h20 fill[0]",
        persp_layer,
        |i| i.fill[0] = -0.0004,
    );
    assert_inst_mutates(
        "perspective layer coefficient h21 fill[1]",
        persp_layer,
        |i| i.fill[1] = 0.0005,
    );
    assert_inst_mutates(
        "perspective layer coefficient h22 fill[2]",
        persp_layer,
        |i| i.fill[2] = 0.98,
    );
    assert_inst_mutates(
        "perspective layer translation h02 uv[0]",
        persp_layer,
        |i| i.uv[0] += 3.0,
    );
    assert_inst_mutates(
        "perspective layer translation h12 uv[1]",
        persp_layer,
        |i| i.uv[1] += 3.0,
    );
    assert_inst_mutates("perspective layer cutout radii", persp_layer, |i| {
        i.radii = [60.0, 60.0, 8.0, 12.0]
    });

    let fade_stops_layer = base_layer().with_fade_stops([100.0, 200.0]);
    assert_eq!(fade_stops_layer.params[3], LAYER_FADE_STOPS_PARAM);
    assert_inst_mutates("layer fade_stops fill[0]", fade_stops_layer, |i| {
        i.fill[0] = 150.0
    });

    let mut mask_layer = base_layer();
    mask_layer.params[3] = LAYER_MASK_PARAM;
    mask_layer.uv = pack_u64_f32(0x1234_5678_9ABC_DEF0);
    assert_inst_mutates("mask layer state hash uv", mask_layer, |i| {
        i.uv = pack_u64_f32(0x0FED_CBA9_8765_4321)
    });

    let mut drop_shadow_layer = base_layer();
    drop_shadow_layer.params[3] = LAYER_DROP_SHADOW_PARAM;
    drop_shadow_layer.uv = pack_u64_f32(0xAAA1_BBB2_CCC3_DDD4);
    assert_inst_mutates("drop-shadow layer state hash uv", drop_shadow_layer, |i| {
        i.uv = pack_u64_f32(0x1111_2222_3333_4444)
    });

    // 5. Kind::LayerEnd — scope/order/position sensitivity in the painter stream.
    tested_kinds.insert(Kind::LayerEnd.as_u8());
    assert!(
        layer_end_idx > 0 && layer_end_idx + 1 < gallery.instances.len(),
        "real LayerEnd must sit inside the stream with neighbouring instances"
    );
    assert_mutates("layer_end removed (unclosed scope)", &|p| {
        p.instances.remove(layer_end_idx);
    });
    assert_mutates("layer_end shifted earlier (narrows layer scope)", &|p| {
        let end = p.instances.remove(layer_end_idx);
        p.instances.insert(layer_end_idx - 1, end);
    });
    assert_mutates("layer_end shifted later (widens layer scope)", &|p| {
        let end = p.instances.remove(layer_end_idx);
        p.instances.insert(layer_end_idx + 1, end);
    });

    // 6..14. Remaining 9 kinds — every single one of all 14 Kind variants covered with targeted
    //        visible-field mutations, including newly fixed `params[2]` edge softness, `Image`
    //        source dimensions `uv.zw`, `Effect` packed 24-bit CPU fallback RGB, and
    //        `BackdropBlur` vibrancy filter sentinel & matrix hash.

    // 6. Kind::Inset
    tested_kinds.insert(Kind::Inset.as_u8());
    let mut inset = synthetic_instance(Kind::Inset);
    inset.params[2] = 0.2; // sharp inset (< 0.3)
    assert_inst_mutates("inset offset uv[0]", inset, |i| i.uv[0] += 2.0);
    assert_inst_mutates("inset spread params[0]", inset, |i| i.params[0] += 1.0);
    assert_inst_mutates("inset sigma threshold params[2]", inset, |i| {
        i.params[2] = 0.4
    });

    // 7. Kind::Gradient
    tested_kinds.insert(Kind::Gradient.as_u8());
    let gradient = synthetic_instance(Kind::Gradient);
    assert_inst_mutates("gradient bottom color uv", gradient, |i| i.uv[1] = 0.9);
    assert_inst_mutates("gradient edge softness params[2]", gradient, |i| {
        i.params[2] = 2.0
    });
    assert_inst_mutates("gradient border width params[0]", gradient, |i| {
        i.params[0] += 1.0
    });

    // 8. Kind::Segment
    tested_kinds.insert(Kind::Segment.as_u8());
    let mut segment = synthetic_instance(Kind::Segment);
    segment.params[0] = 0.25; // subpixel hairline half-width
    segment.params[2] = 0.0; // butt cap
    assert_inst_mutates("segment endpoint radii[2]", segment, |i| i.radii[2] += 5.0);
    assert_inst_mutates("segment hairline half-width params[0]", segment, |i| {
        i.params[0] = 0.4
    });
    assert_inst_mutates("segment round cap params[2]", segment, |i| {
        i.params[2] = 1.0
    });

    // 9. Kind::Triangle
    tested_kinds.insert(Kind::Triangle.as_u8());
    let triangle = synthetic_instance(Kind::Triangle);
    assert_inst_mutates("triangle 3rd vertex uv[0]", triangle, |i| i.uv[0] += 4.0);
    assert_inst_mutates("triangle aa edge mask params[0]", triangle, |i| {
        i.params[0] = 7.0
    });
    assert_inst_mutates("triangle fill color", triangle, |i| i.fill[2] = 0.1);

    // 10. Kind::Image
    tested_kinds.insert(Kind::Image.as_u8());
    let image = synthetic_instance(Kind::Image);
    assert_inst_mutates("image opacity fill[3]", image, |i| i.fill[3] = 0.5);
    assert_inst_mutates("image flags params[2]", image, |i| i.params[2] = 4.0);
    assert_inst_mutates("image wrap mode params[3]", image, |i| i.params[3] = 3.0);
    assert_inst_mutates("image wrapped placement border", image, |i| {
        i.border[2] += 10.0
    });
    assert_inst_mutates("image source texel width uv[2]", image, |i| i.uv[2] += 16.0);

    // 11. Kind::Dashed (both dashed-border mode `uv[3] == 0.0` AND text-decoration mode `uv[3] > 0.5`)
    tested_kinds.insert(Kind::Dashed.as_u8());
    let mut dashed_border = synthetic_instance(Kind::Dashed);
    dashed_border.uv = [6.0, 4.0, 0.0, 0.0];
    assert_inst_mutates("dashed border dash length uv[0]", dashed_border, |i| {
        i.uv[0] += 3.0
    });
    assert_inst_mutates(
        "dashed border edge softness params[2]",
        dashed_border,
        |i| i.params[2] = 2.0,
    );
    assert_inst_mutates("dashed border bottom color border", dashed_border, |i| {
        i.border[0] = 0.9
    });
    let mut deco_line = synthetic_instance(Kind::Dashed);
    deco_line.uv = [6.0, 2.0, 0.0, 2.0]; // dashed text decoration
    assert_inst_mutates("dashed text decoration mode uv[3]", deco_line, |i| {
        i.uv[3] = 3.0
    });
    assert_inst_mutates(
        "dashed text decoration thickness params[0]",
        deco_line,
        |i| i.params[0] = 0.5,
    );

    // 12. Kind::Radial
    tested_kinds.insert(Kind::Radial.as_u8());
    let radial = synthetic_instance(Kind::Radial);
    assert_inst_mutates("radial stop t0 params[0]", radial, |i| i.params[0] = 0.25);
    assert_inst_mutates("radial stop t1 params[3]", radial, |i| i.params[3] = 0.5);
    assert_inst_mutates("radial edge softness params[2]", radial, |i| {
        i.params[2] = 2.0
    });
    assert_inst_mutates("radial geometry uv[2]", radial, |i| i.uv[2] = -1.0);

    // 13. Kind::Effect
    tested_kinds.insert(Kind::Effect.as_u8());
    let mut effect = synthetic_instance(Kind::Effect);
    let (fb_fill, fb_bw) =
        Instance::pack_effect_fallback(Color::srgb(0x6699cc), 1.0, Color::srgb(0x1a334d));
    effect.fill = [fb_fill[0], fb_fill[1], fb_fill[2], 1.0];
    effect.border = [42.0, 0.0, 0.0, fb_bw];
    assert_inst_mutates("effect mark border[0]", effect, |i| i.border[0] = 43.0);
    assert_inst_mutates("effect slant border[2]", effect, |i| i.border[2] = 0.2);
    assert_inst_mutates("effect bleed params[2]", effect, |i| i.params[2] += 4.0);
    assert_inst_mutates("effect data uv[0]", effect, |i| i.uv[0] += 1.0);
    assert_inst_mutates(
        "effect packed 24-bit CPU fallback fill[0] LSB",
        effect,
        |i| i.fill[0] += 1.0,
    );

    // 14. Kind::BackdropBlur
    tested_kinds.insert(Kind::BackdropBlur.as_u8());
    let mut blur = synthetic_instance(Kind::BackdropBlur);
    blur.params = [12.0, Kind::BackdropBlur.as_f32(), 0.0, 1.0];
    blur.uv = [0.0; 4];
    assert_inst_mutates("backdrop_blur sigma params[0]", blur, |i| {
        i.params[0] += 4.0
    });
    assert_inst_mutates("backdrop_blur opacity fill[3]", blur, |i| i.fill[3] = 0.6);
    assert_inst_mutates("backdrop_blur scale params[3]", blur, |i| i.params[3] = 2.0);
    assert_inst_mutates(
        "backdrop_blur vibrancy filter sentinel params[2]",
        blur,
        |i| {
            i.params[2] = BACKDROP_FILTER_PARAM;
            i.uv = pack_u64_f32(0x1122_3344_5566_7788);
        },
    );
    let mut filtered_blur = blur;
    filtered_blur.params[2] = BACKDROP_FILTER_PARAM;
    filtered_blur.uv = pack_u64_f32(0x1122_3344_5566_7788);
    assert_inst_mutates(
        "backdrop_blur vibrancy filter color-matrix hash uv",
        filtered_blur,
        |i| i.uv = pack_u64_f32(0x8877_6655_4433_2211),
    );

    // Exhaustive guarantee: all 14 `Kind` variants must be covered above.
    assert_eq!(
        tested_kinds.len(),
        Kind::COUNT,
        "mutation test must cover all {} Rune Kind variants (covered: {:?})",
        Kind::COUNT,
        tested_kinds
    );

    // Structural stream mutations: add, remove, reorder, kind change, canvas size, blend space,
    // global scroll-fade stops.
    assert_mutates("add instance", &|p| {
        p.instances.push(synthetic_instance(Kind::Rect))
    });
    assert_mutates("remove instance", &|p| {
        p.instances.pop();
    });
    assert_mutates("reorder instances (z-order)", &|p| {
        p.instances.swap(rect_idx, glyph_idx);
    });
    assert_mutates("change instance kind", &|p| {
        p.instances[rect_idx].params[1] = Kind::Shadow.as_f32();
    });
    assert_mutates("canvas size change", &|p| p.size.0 += 1);
    assert_mutates("blend space toggle", &|p| p.srgb_blend = !p.srgb_blend);
    assert_mutates("global fade_stops change", &|p| p.fade_stops[0] += 10.0);

    // Element shader side-table visible inputs (`crates/rune-render-core/src/element_shader/
    // abi.rs:91-110`): `logical_size` (`u_rune.size`), `element_rect`, `scale`, `time`,
    // `param_count`, `params`, `pending`, `spec`, and auxiliary texture crop span `atlas_uv.zw`,
    // `place_rect`, `size`, `flags`, and bound presence.
    let mut with_shader = gallery.clone();
    let (_, sh_idx) = attach_synthetic_element_shader(&mut with_shader);
    let shader_base = hash_scaled_paint(&with_shader);
    for (label, mutate) in [
        (
            "element_shader logical_size width +8pt",
            (|sh: &mut ElementShaderDraw| sh.logical_size[0] += 8.0) as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader logical_size width fractional +0.25pt",
            (|sh: &mut ElementShaderDraw| sh.logical_size[0] += 0.25) as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader logical_size height +4pt",
            (|sh: &mut ElementShaderDraw| sh.logical_size[1] += 4.0) as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader element_rect width +2px",
            (|sh: &mut ElementShaderDraw| sh.element_rect[2] += 2.0) as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader scale change",
            (|sh: &mut ElementShaderDraw| sh.scale = 1.5) as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader time change",
            (|sh: &mut ElementShaderDraw| sh.time += 0.5) as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader param_count change",
            (|sh: &mut ElementShaderDraw| sh.param_count = 3) as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader params value change",
            (|sh: &mut ElementShaderDraw| sh.params[0][0] = 0.9) as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader pending mode change",
            (|sh: &mut ElementShaderDraw| sh.pending = ShaderPending::Hidden)
                as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader spec source change",
            (|sh: &mut ElementShaderDraw| {
                sh.spec = ShaderSpec::new(
                    "@fragment fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> { return vec4<f32>(1.0); }",
                );
            }) as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader texture crop span width atlas_uv[2]",
            (|sh: &mut ElementShaderDraw| sh.textures[0].atlas_uv[2] += 8.0)
                as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader texture crop span height atlas_uv[3]",
            (|sh: &mut ElementShaderDraw| sh.textures[0].atlas_uv[3] += 8.0)
                as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader texture crop span invalidated atlas_uv[2] -> 0.0",
            (|sh: &mut ElementShaderDraw| sh.textures[0].atlas_uv[2] = 0.0)
                as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader texture place_rect x shift",
            (|sh: &mut ElementShaderDraw| sh.textures[0].place_rect[0] += 2.0)
                as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader texture source size width",
            (|sh: &mut ElementShaderDraw| sh.textures[0].size[0] += 16.0)
                as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader texture flags bitmask",
            (|sh: &mut ElementShaderDraw| sh.textures[0].flags |= 4) as fn(&mut ElementShaderDraw),
        ),
        (
            "element_shader texture unbound page -> None",
            (|sh: &mut ElementShaderDraw| sh.textures[0].page = None) as fn(&mut ElementShaderDraw),
        ),
    ] {
        let mut mutated = with_shader.clone();
        mutate(&mut mutated.element_shaders[sh_idx]);
        assert_ne!(
            hash_scaled_paint(&mutated),
            shader_base,
            "visible mutation `{label}` must change paint_hash"
        );
    }
}

fn count_notdef_glyphs(
    ts: &mut TextSystem,
    sample: &str,
    style: rune::TextStyle,
) -> (usize, usize) {
    let layout = ts.layout_live(sample, style, 1.0);
    let mut total = 0usize;
    let mut notdef = 0usize;
    for line in layout.lines() {
        for run in line.glyph_runs() {
            for g in run.glyphs() {
                total += 1;
                if g.id == 0 {
                    notdef += 1;
                }
            }
        }
    }
    (total, notdef)
}

#[test]
fn golden_scenes_use_only_bundled_fonts_without_system_fallback() {
    // 1. Verify strict isolated `TextSystem` explicitly disables OS system fonts AND Rune's
    //    default bundled Inter face, resolving strictly to `pp-design`'s bundled Geist and
    //    JetBrains Mono.
    let mut strict_probe = isolated_text_system(SANS_PRIMARY, MONO_PRIMARY, false, false);
    assert!(strict_probe.is_isolated());
    assert!(!strict_probe.system_fonts_allowed());
    assert_eq!(
        strict_probe.resolved_family(Family::Sans).as_deref(),
        Some(SANS_PRIMARY)
    );
    assert_eq!(
        strict_probe.resolved_family(Family::Mono).as_deref(),
        Some(MONO_PRIMARY)
    );

    // 2. Non-tautological negative control: confirm the strict bundled-only `TextSystem`
    //    genuinely blocks OS fallback by emitting `.notdef` (glyph id 0) for characters absent
    //    from Geist/JetBrains Mono (e.g. CJK ideographs), while covering all `Keycap` and ASCII
    //    UI labels with zero `.notdef` glyphs.
    let resolved = resolve_theme(&ThemeSpec::lantern());
    let ds = Ds::from_resolved(&resolved);
    let (cjk_total, cjk_notdef) = count_notdef_glyphs(&mut strict_probe, "日本語", ds.ty.ui);
    assert!(
        cjk_total > 0 && cjk_notdef == cjk_total,
        "strict bundled-only TextSystem must refuse system fallback and emit .notdef for unbundled CJK (total={cjk_total}, notdef={cjk_notdef})"
    );
    for (label, style) in [
        ("Ctrl+K", ds.ty.keycap),
        ("Ctrl C", ds.ty.keycap),
        ("Pocket Dark / Lantern 0123456789", ds.ty.ui),
        (
            "fn resolve_theme(spec: &ThemeSpec) -> ResolvedTheme",
            ds.ty.metadata,
        ),
    ] {
        let (total, notdef) = count_notdef_glyphs(&mut strict_probe, label, style);
        assert!(
            total > 0 && notdef == 0,
            "bundled fonts must shape `{label}` with zero .notdef glyphs (total={total}, notdef={notdef})"
        );
    }

    // 3. Dedicated `Keycap` render parity check: `Keycap::new("Ctrl+K")` must render identically
    //    with `system_fonts(false) + bundled_fonts(false)` vs `system_fonts(true) + bundled_fonts(true)`.
    fn render_keycap_probe(spec: &ThemeSpec, cx: &mut Cx<ThemeSpec>) -> El {
        let resolved = resolve_theme(spec);
        let ds = Ds::from_resolved(&resolved);
        cx.reduced_motion(true);
        row()
            .key("keycap-probe-root")
            .size(240.0, 64.0)
            .padding(12.0)
            .gap(8.0)
            .fill(ds.tokens.surface.pane)
            .child(Keycap::new("Ctrl+K").aria_label("Command K").build(ds))
            .child(Keycap::new("Ctrl C").aria_label("Copy").build(ds))
    }
    let keycap_strict_ts = isolated_text_system(SANS_PRIMARY, MONO_PRIMARY, false, false);
    let keycap_system_ts = isolated_text_system(DEFAULT_SANS_STACK, DEFAULT_MONO_STACK, true, true);
    let mut kc_strict = new_headless_runtime_with_fonts(
        ThemeSpec::lantern(),
        render_keycap_probe,
        (240.0, 64.0),
        1.0,
        keycap_strict_ts,
    );
    let mut kc_system = new_headless_runtime_with_fonts(
        ThemeSpec::lantern(),
        render_keycap_probe,
        (240.0, 64.0),
        1.0,
        keycap_system_ts,
    );
    kc_strict.frame(0.0);
    kc_strict.frame(0.05);
    kc_system.frame(0.0);
    kc_system.frame(0.05);
    let kc_strict_paint = kc_strict.paint_at_scale(1.0).expect("strict keycap paint");
    let kc_system_paint = kc_system.paint_at_scale(1.0).expect("system keycap paint");
    assert!(
        count_kinds(&kc_strict_paint)
            .get("glyph")
            .copied()
            .unwrap_or(0)
            >= 10,
        "Keycap probe must render glyphs for `Ctrl+K` and `Ctrl C`"
    );
    assert_eq!(
        hash_element_tree(&kc_strict),
        hash_element_tree(&kc_system),
        "Keycap layout must not change when system fallback fonts are enabled"
    );
    assert_eq!(
        count_kinds(&kc_strict_paint),
        count_kinds(&kc_system_paint),
        "Keycap kind counts must not change when system fallback fonts are enabled"
    );
    assert_eq!(
        hash_scaled_paint(&kc_strict_paint),
        hash_scaled_paint(&kc_system_paint),
        "Keycap paint_hash must not change when system fallback fonts are enabled"
    );

    // 4. Full 6-scene parity check: toggling OS system font discovery (`system_fonts(false)` +
    //    `bundled_fonts(false)` + exact `"Geist"`/`"JetBrains Mono"` vs `system_fonts(true)` +
    //    `bundled_fonts(true)` + full CSS fallback stacks) must not change structure, kind counts,
    //    or paint digests across any golden scene.
    for scene in [
        SceneKind::ControlsMatrix,
        SceneKind::ComponentGallery,
        SceneKind::OverlaysAndFocus,
        SceneKind::PopoverAndMenu,
        SceneKind::DataAndDiff,
        SceneKind::VirtualSidebar,
    ] {
        let viewport = (1024.0, 768.0);
        let strict_ts = isolated_text_system(SANS_PRIMARY, MONO_PRIMARY, false, false);
        assert!(!strict_ts.system_fonts_allowed());
        let mut strict_rt = new_headless_runtime_with_fonts(
            SnapshotState::new(scene, ThemeSpec::lantern(), viewport.0),
            render_snapshot_scene,
            viewport,
            1.0,
            strict_ts,
        );
        strict_rt.frame(0.0);
        strict_rt.frame(0.05);
        let strict_paint = strict_rt.paint_at_scale(1.0).expect("strict paint");
        let (strict_struct, _) = hash_element_tree(&strict_rt);

        let system_ts = isolated_text_system(DEFAULT_SANS_STACK, DEFAULT_MONO_STACK, true, true);
        let mut system_rt = new_headless_runtime_with_fonts(
            SnapshotState::new(scene, ThemeSpec::lantern(), viewport.0),
            render_snapshot_scene,
            viewport,
            1.0,
            system_ts,
        );
        system_rt.frame(0.0);
        system_rt.frame(0.05);
        let system_paint = system_rt.paint_at_scale(1.0).expect("system paint");
        let (system_struct, _) = hash_element_tree(&system_rt);

        assert!(
            count_kinds(&strict_paint)
                .get("glyph")
                .copied()
                .unwrap_or(0)
                > 0,
            "{}: strict bundled-only scene must render glyph instances",
            scene.id()
        );
        assert_eq!(
            strict_struct,
            system_struct,
            "{}: structure_hash must be identical with system_fonts(false) vs system_fonts(true)",
            scene.id()
        );
        assert_eq!(
            count_kinds(&strict_paint),
            count_kinds(&system_paint),
            "{}: kind counts must be identical with system_fonts(false) vs system_fonts(true)",
            scene.id()
        );
        assert_eq!(
            hash_scaled_paint(&strict_paint),
            hash_scaled_paint(&system_paint),
            "{}: paint_hash must be identical with system_fonts(false) vs system_fonts(true)",
            scene.id()
        );

        // Also assert zero `.notdef` glyphs across every element label captured in the scene tree
        // when shaped by the strict bundled-only `TextSystem`.
        let labels: Vec<String> = strict_rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.label)
            .collect();
        assert!(
            !labels.is_empty(),
            "{}: scene must expose non-empty text/accessible labels for .notdef verification",
            scene.id()
        );
        let (_, strict_text) = strict_rt.split_state_and_text_mut();
        for label in labels {
            let (_, notdef) = count_notdef_glyphs(strict_text, &label, ds.ty.ui);
            assert_eq!(
                notdef,
                0,
                "{}: accessible/visible label `{label}` produced .notdef under strict bundled-only fonts",
                scene.id()
            );
        }
    }
}
