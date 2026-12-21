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
//! - Bundled SIL OFL 1.1 WOFF2 fonts (`Geist`, `JetBrains Mono`) and ASCII-safe golden labels
//!   (avoiding `Route::Keyboard` symbols like `⌘` that Rune routes to macOS `.SF NS` ahead of
//!   bundled faces)
//! - `set_system_reduced_motion(true)`
//!
//! Visual regression checking uses a kind-aware, platform-neutral semantic paint digest
//! ([`hash_scaled_paint`], manifest `schema_version: 2`) that hashes every [`rune::render::Kind`]'s
//! visible semantics (geometry, colors, borders, radii, gradients, opacity, clips, fades, z-order,
//! and per-kind counts) while intentionally excluding only nonvisual rasterizer/atlas metadata:
//! - `Kind::Glyph`: atlas `uv`, atlas page `params[2]`, platform gamma `params[3]`
//!   (`coverage_exponent`), Windfoil outline-store `border` (`[record, hint, radius, coverage]`),
//!   and rasterizer-mode `radii` (`[lcd, 0, 0, 0]` / outline `[pen, scale, zoom]`).
//! - `Kind::Image`: image atlas `uv` and atlas page `params[0]`.
//! - `Kind::Layer`: internal `uv` state-hash (`pack_u64_f32`).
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
use std::collections::BTreeMap;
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
use pp_design::typography::{DEFAULT_MONO_STACK, DEFAULT_SANS_STACK, core_font_bytes};
use rune::render::{Instance, Kind, LAYER_FADE_STOPS_PARAM};
use rune::{
    Cx, El, Env, FontSmoothing, Key, KeyEvent, Mods, RendererKind, Runtime, ScaledPaint, TextEdit,
    col, row, text,
};
use serde::{Deserialize, Serialize};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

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

const MANIFEST_SCHEMA_VERSION: u32 = 2;

#[inline]
fn q_px(v: f32) -> i64 {
    if v.is_finite() {
        (v * 2.0).round() as i64
    } else if v.is_nan() {
        i64::MIN
    } else if v.is_sign_positive() {
        i64::MAX
    } else {
        i64::MIN + 1
    }
}

#[inline]
fn q_col(v: f32) -> i64 {
    if v.is_finite() {
        (v * 255.0).round() as i64
    } else if v.is_nan() {
        i64::MIN
    } else if v.is_sign_positive() {
        i64::MAX
    } else {
        i64::MIN + 1
    }
}

#[inline]
fn q_param(v: f32) -> i64 {
    if v.is_finite() {
        (v * 1000.0).round() as i64
    } else if v.is_nan() {
        i64::MIN
    } else if v.is_sign_positive() {
        i64::MAX
    } else {
        i64::MIN + 1
    }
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

/// Hashes one [`Instance`]'s platform-neutral visible semantics by exhaustive [`Kind`] dispatch.
///
/// Intentionally excluded nonvisual/rasterizer-sensitive fields:
/// - `Kind::Glyph`: atlas `uv`, atlas page `params[2]`, platform gamma `params[3]`
///   (`coverage_exponent`), Windfoil outline-store `border` (`[record, hint, radius, coverage]`),
///   and rasterizer-mode `radii` (`[lcd, 0, 0, 0]` / outline `[pen, scale, zoom]`).
/// - `Kind::Image`: image atlas `uv` and atlas page `params[0]`.
/// - `Kind::Layer`: internal `uv` state-hash (`pack_u64_f32`).
fn hash_instance(h: &mut u64, inst: &Instance) {
    match inst.kind() {
        Some(Kind::Rect) => {
            fnv_u64(h, u64::from(Kind::Rect.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_col4(h, inst.fill);
            fnv_col4(h, inst.border);
            fnv_u64(h, q_px(inst.params[0]) as u64); // border width
            fnv_u64(h, q_col(inst.params[3]) as u64); // opacity (border_over)
            // `uv` encodes slant (`uv[3] == -1.0`), band window (`uv[2] < 0.0`), or per-side
            // border widths (`[top, right, bottom, left]`) — all visible geometry.
            if inst.uv[3] == -1.0 {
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
            fnv_px4(h, inst.radii);
            fnv_col4(h, inst.fill);
            fnv_u64(h, q_px(inst.params[2]) as u64); // Gaussian sigma
            if inst.uv[2] < 0.0 {
                fnv_u64(h, 1);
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
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
            // Skip `uv` (atlas coords), `params[2]` (atlas page), `params[3]` (OS coverage
            // gamma exponent), `border` (outline-store metadata), and `radii` (LCD/outline flags).
        }
        Some(Kind::Inset) => {
            fnv_u64(h, u64::from(Kind::Inset.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_col4(h, inst.fill);
            fnv_u64(h, q_px(inst.params[0]) as u64); // spread
            fnv_u64(h, q_px(inst.params[2]) as u64); // sigma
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
            fnv_u64(h, q_col(inst.params[3]) as u64); // opacity (border_over)
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::Segment) => {
            fnv_u64(h, u64::from(Kind::Segment.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii); // [x0, y0, x1, y1]
            fnv_col4(h, inst.fill);
            fnv_u64(h, q_px(inst.params[0]) as u64); // half width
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
            fnv_u64(h, q_param(inst.params[2]) as u64); // image flags
            fnv_u64(h, q_param(inst.params[3]) as u64); // wrap mode
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
            // Skip `uv` (image atlas texel rect) and `params[0]` (image atlas page).
        }
        Some(Kind::Layer) => {
            fnv_u64(h, u64::from(Kind::Layer.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_u64(h, q_col(inst.fill[3]) as u64); // layer opacity
            fnv_param4(h, inst.border); // turned rotation/pivot or transform payload
            fnv_u64(h, q_param(inst.params[0]) as u64); // blend/isolation flags
            fnv_u64(h, q_px(inst.params[2]) as u64); // layer blur sigma
            fnv_u64(h, q_param(inst.params[3]) as u64); // layer mode sentinel
            if inst.params[3].to_bits() == LAYER_FADE_STOPS_PARAM.to_bits() {
                fnv_u64(h, q_param(inst.fill[0]) as u64);
                fnv_u64(h, q_param(inst.fill[1]) as u64);
            }
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
            // Skip `uv` (internal layer state_hash) and `radii`.
        }
        Some(Kind::LayerEnd) => {
            fnv_u64(h, u64::from(Kind::LayerEnd.as_u8()));
        }
        Some(Kind::Dashed) => {
            fnv_u64(h, u64::from(Kind::Dashed.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_col4(h, inst.fill);
            fnv_col4(h, inst.border);
            fnv_u64(h, q_px(inst.params[0]) as u64); // stroke width
            fnv_u64(h, q_px(inst.uv[0]) as u64); // dash / period
            fnv_u64(h, q_px(inst.uv[1]) as u64); // gap / aux
            fnv_u64(h, q_px(inst.uv[2]) as u64); // phase
            fnv_u64(h, q_param(inst.uv[3]) as u64); // decoration mode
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
                fnv_u64(h, q_param(*v) as u64);
            }
            fnv_u64(h, q_col(inst.fill[3]) as u64);
            fnv_param4(h, inst.border);
            fnv_u64(h, q_param(inst.params[0]) as u64);
            fnv_u64(h, q_px(inst.params[2]) as u64);
            fnv_u64(h, q_param(inst.params[3]) as u64);
            fnv_param4(h, inst.uv);
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
        Some(Kind::BackdropBlur) => {
            fnv_u64(h, u64::from(Kind::BackdropBlur.as_u8()));
            fnv_px4(h, inst.rect);
            fnv_px4(h, inst.radii);
            fnv_u64(h, q_col(inst.fill[3]) as u64);
            fnv_u64(h, q_px(inst.params[0]) as u64); // blur sigma
            fnv_u64(h, q_param(inst.params[3]) as u64); // scale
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
            fnv_px4(h, inst.clip);
            fnv_fade(h, inst.fade);
        }
    }
}

/// Computes a deterministic, platform-neutral 64-bit semantic visual digest over a Rune
/// [`ScaledPaint`] stream.
///
/// Hashes canvas size, blend space, instance count, painter order, and each instance's
/// kind-specific visible semantics while skipping only genuinely nonvisual/rasterizer-sensitive
/// metadata (glyph/image atlas UV and page indices, platform gamma coverage exponents, outline
/// store record indices, LCD flags, and internal layer state hashes).
fn hash_scaled_paint(paint: &ScaledPaint) -> String {
    let mut h = FNV_OFFSET;
    fnv_u64(&mut h, paint.size.0 as u64);
    fnv_u64(&mut h, paint.size.1 as u64);
    fnv_u64(&mut h, u64::from(paint.srgb_blend));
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

fn configure_headless_runtime<S: 'static>(rt: &mut Runtime<S>) {
    rt.set_renderer_kind(RendererKind::Cpu);
    // Pin an OS-independent analytic rasterization mode (`ApplePipeline::UNSMOOTHED`): Rune's
    // `FontSmoothing::default()` switches between `On` on macOS and `WindfoilChromium` on
    // Linux/Windows, and `WindfoilChromium` itself branches on `cfg!(not(target_os = "macos"))`
    // for vertical TrueType hinting. `FontSmoothing::Off` runs identical pure-Rust arithmetic on
    // every OS without consulting host `AppleFontSmoothing` preferences.
    rt.set_font_smoothing(FontSmoothing::Off);
    for bytes in core_font_bytes() {
        rt.add_static_font(bytes);
    }
    rt.set_font_families(DEFAULT_SANS_STACK, DEFAULT_MONO_STACK);
    rt.set_system_reduced_motion(true);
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
    let mut rt = Runtime::new(
        SnapshotState::new(scene, spec.clone(), viewport.0),
        render_snapshot_scene,
        viewport,
        Env::new(true, scale),
    );
    configure_headless_runtime(&mut rt);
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
    let mut rt = Runtime::new(
        SnapshotState::new(scene, spec, viewport.0),
        render_snapshot_scene,
        viewport,
        Env::new(true, scale),
    );
    configure_headless_runtime(&mut rt);
    rt.frame(0.0);
    rt.frame(0.05);
    rt.paint_at_scale(scale)
        .expect("paint_at_scale must succeed")
}

fn synthetic_instance(kind: Kind) -> Instance {
    Instance {
        rect: [16.0, 24.0, 120.0, 40.0],
        radii: [6.0, 6.0, 6.0, 6.0],
        fill: [0.2, 0.4, 0.8, 1.0],
        border: [0.1, 0.2, 0.3, 1.0],
        params: [1.0, kind.as_f32(), 4.0, 1.0],
        uv: [0.5, 0.25, 0.75, 1.0],
        clip: [0.0, 0.0, 1280.0, 840.0],
        fade: [0, 0, 0, 0],
    }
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

    // 1. Glyph atlas UV packing differences across parallel runs / platforms.
    let mut uv_mutated = gallery.clone();
    for (i, inst) in uv_mutated.instances.iter_mut().enumerate() {
        if inst.kind() == Some(Kind::Glyph) {
            inst.uv = [(i * 13 % 1024) as f32, (i * 29 % 1024) as f32, 18.0, 18.0];
        }
    }
    assert_eq!(
        hash_scaled_paint(&uv_mutated),
        baseline,
        "glyph atlas UV allocation order must not affect paint_hash"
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

    // 5. Combined nonvisual glyph metadata + sub-quantization float noise + `-0.0` sign.
    let mut combined = gallery.clone();
    for (i, inst) in combined.instances.iter_mut().enumerate() {
        match inst.kind() {
            Some(Kind::Glyph) => {
                inst.uv = [(i * 17 % 2048) as f32, (i * 31 % 2048) as f32, 0.0, 0.0];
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
            Some(Kind::Layer) => {
                // Internal layer `state_hash` in `uv` and unused `radii`.
                inst.uv = [1234.0, 5678.0, 9012.0, 3456.0];
                inst.radii = [9.0, 9.0, 9.0, 9.0];
            }
            _ => {}
        }
    }
    assert_eq!(
        hash_scaled_paint(&combined),
        baseline,
        "combined nonvisual glyph/layer metadata and sub-quantization noise must not affect paint_hash"
    );

    // 6. Image atlas UV and page index invariance.
    let mut with_img = gallery.clone();
    with_img.instances.push(synthetic_instance(Kind::Image));
    let img_base = hash_scaled_paint(&with_img);
    let mut with_img_repacked = with_img.clone();
    let img_last = with_img_repacked.instances.last_mut().unwrap();
    img_last.uv = [512.0, 256.0, 64.0, 64.0];
    img_last.params[0] = 3.0; // image atlas page
    assert_eq!(
        hash_scaled_paint(&with_img_repacked),
        img_base,
        "image atlas UV and page index must not affect paint_hash"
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

    let assert_mutates = |label: &str, f: &dyn Fn(&mut ScaledPaint)| {
        let mut mutated = gallery.clone();
        f(&mut mutated);
        assert_ne!(
            hash_scaled_paint(&mutated),
            base_gallery,
            "visible mutation `{label}` must change paint_hash"
        );
    };

    // Rect visible mutations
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
    assert_mutates("rect opacity params[3]", &|p| {
        p.instances[rect_idx].params[3] = 0.5
    });
    assert_mutates("rect slant uv", &|p| {
        p.instances[rect_idx].uv = [0.25, 0.0, 0.0, -1.0]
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

    // Glyph visible mutations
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

    // Layer visible mutations
    assert_mutates("layer opacity", &|p| p.instances[layer_idx].fill[3] = 0.5);
    assert_mutates("layer blur sigma", &|p| {
        p.instances[layer_idx].params[2] += 2.0
    });
    assert_mutates("layer blend/isolation flags", &|p| {
        p.instances[layer_idx].params[0] += 1.0
    });

    // Structural stream mutations: add, remove, reorder, kind change, canvas size, blend space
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

    // Real Shadow visible mutations (on OverlaysAndFocus Pocket Dark)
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
    let mut shadow_sigma = overlays.clone();
    shadow_sigma.instances[shadow_idx].params[2] += 2.0;
    assert_ne!(
        hash_scaled_paint(&shadow_sigma),
        base_overlays,
        "shadow sigma change must change paint_hash"
    );
    let mut shadow_alpha = overlays.clone();
    shadow_alpha.instances[shadow_idx].fill[3] *= 0.5;
    assert_ne!(
        hash_scaled_paint(&shadow_alpha),
        base_overlays,
        "shadow color/alpha change must change paint_hash"
    );

    // Additional kind-specific visible semantic fields (Gradient bottom color, Inset offset,
    // Triangle 3rd vertex, Dashed pattern, Radial stop t1, Image opacity).
    for (label, kind, mutate) in [
        (
            "gradient bottom color uv",
            Kind::Gradient,
            (|i: &mut Instance| i.uv[1] = 0.9) as fn(&mut Instance),
        ),
        (
            "inset offset uv[0]",
            Kind::Inset,
            (|i: &mut Instance| i.uv[0] += 2.0) as fn(&mut Instance),
        ),
        (
            "triangle 3rd vertex uv[0]",
            Kind::Triangle,
            (|i: &mut Instance| i.uv[0] += 4.0) as fn(&mut Instance),
        ),
        (
            "dashed pattern dash length uv[0]",
            Kind::Dashed,
            (|i: &mut Instance| i.uv[0] += 3.0) as fn(&mut Instance),
        ),
        (
            "radial stop t1 params[3]",
            Kind::Radial,
            (|i: &mut Instance| i.params[3] = 0.5) as fn(&mut Instance),
        ),
        (
            "image opacity fill[3]",
            Kind::Image,
            (|i: &mut Instance| i.fill[3] = 0.5) as fn(&mut Instance),
        ),
    ] {
        let mut with_kind = gallery.clone();
        with_kind.instances.push(synthetic_instance(kind));
        let kind_base = hash_scaled_paint(&with_kind);
        let mut mutated = with_kind.clone();
        mutate(mutated.instances.last_mut().unwrap());
        assert_ne!(
            hash_scaled_paint(&mutated),
            kind_base,
            "visible mutation `{label}` must change paint_hash"
        );
    }
}

#[test]
fn golden_scenes_use_only_bundled_fonts_without_system_fallback() {
    for scene in [
        SceneKind::ControlsMatrix,
        SceneKind::ComponentGallery,
        SceneKind::OverlaysAndFocus,
        SceneKind::PopoverAndMenu,
        SceneKind::DataAndDiff,
        SceneKind::VirtualSidebar,
    ] {
        let viewport = (1024.0, 768.0);
        let mut default_rt = Runtime::new(
            SnapshotState::new(scene, ThemeSpec::lantern(), viewport.0),
            render_snapshot_scene,
            viewport,
            Env::new(true, 1.0),
        );
        configure_headless_runtime(&mut default_rt);
        default_rt.frame(0.0);
        default_rt.frame(0.05);
        let default_paint = default_rt.paint_at_scale(1.0).expect("default paint");
        let (default_struct, _) = hash_element_tree(&default_rt);

        let mut strict_rt = Runtime::new(
            SnapshotState::new(scene, ThemeSpec::lantern(), viewport.0),
            render_snapshot_scene,
            viewport,
            Env::new(true, 1.0),
        );
        configure_headless_runtime(&mut strict_rt);
        strict_rt.set_font_families("Geist", "JetBrains Mono");
        strict_rt.frame(0.0);
        strict_rt.frame(0.05);
        let strict_paint = strict_rt.paint_at_scale(1.0).expect("strict paint");
        let (strict_struct, _) = hash_element_tree(&strict_rt);

        assert_eq!(
            default_struct,
            strict_struct,
            "{}: structure_hash must not depend on system fallback fonts",
            scene.id()
        );
        assert_eq!(
            count_kinds(&default_paint),
            count_kinds(&strict_paint),
            "{}: kind counts must not depend on system fallback fonts",
            scene.id()
        );
        assert_eq!(
            hash_scaled_paint(&default_paint),
            hash_scaled_paint(&strict_paint),
            "{}: paint_hash must not depend on system fallback fonts",
            scene.id()
        );
    }
}
