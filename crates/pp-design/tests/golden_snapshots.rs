//! Deterministic headless Rune render + structural golden snapshot tests across
//! Pocket Dark, Pocket Light, Lantern, and Comfortable/Compact/Tight densities.
//!
//! Uses bundled WOFF2 fonts (`Geist`, `JetBrains Mono`, `NerdFontsSymbolsMono`) with
//! `RendererKind::Cpu` and `Runtime::paint_at_scale`, verifying:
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
    ControlSize, DiffFileStatus, DiffFrame, DiffHunk, DiffLayoutMode, DiffLine, Ds,
    GroupedListIndex, IconButton, Keycap, ListRow, MetricTile, MetricTone, ProgressBar,
    ProgressTone, SearchField, SectionCard, SegmentItem, SegmentedControl, StatusDot,
    StickyGroupHeader, Switch, Table, TableAlign, TableColumn, TableRow, TagChip, TextField,
    Toggle, VirtualEntry, VirtualList, Well,
};
use pp_design::tokens::{Density, ThemeSpec, resolve_theme, to_srgb_u32};
use pp_design::typography::{DEFAULT_MONO_STACK, DEFAULT_SANS_STACK, core_font_bytes};
use rune::{Cx, El, Env, RendererKind, Runtime, ScaledPaint, TextEdit, col, row, text};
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

#[inline]
fn q_px(v: f32) -> i64 {
    if v.is_finite() {
        (v * 2.0).round() as i64
    } else {
        0
    }
}

#[inline]
fn q_col(v: f32) -> i64 {
    if v.is_finite() {
        (v * 255.0).round() as i64
    } else {
        0
    }
}

/// Computes a deterministic 64-bit visual digest over a Rune [`ScaledPaint`] stream.
///
/// Hashes canvas size, instance count, and each instance's quantized `(rect, radii, fill, border,
/// params[0..=2], clip)` while ignoring glyph-atlas packing `uv` coordinates so the hash is
/// deterministic across parallel test runs and independent of atlas allocation order.
fn hash_scaled_paint(paint: &ScaledPaint) -> String {
    let mut h = FNV_OFFSET;
    fnv_u64(&mut h, paint.size.0 as u64);
    fnv_u64(&mut h, paint.size.1 as u64);
    fnv_u64(&mut h, paint.instances.len() as u64);
    for inst in &paint.instances {
        for v in inst.rect {
            fnv_u64(&mut h, q_px(v) as u64);
        }
        for v in inst.radii {
            fnv_u64(&mut h, q_px(v) as u64);
        }
        for v in inst.fill {
            fnv_u64(&mut h, q_col(v) as u64);
        }
        for v in inst.border {
            fnv_u64(&mut h, q_col(v) as u64);
        }
        // border_width, kind, shadow_sigma (skip glyph atlas coverage/uv)
        for v in &inst.params[..3] {
            fnv_u64(&mut h, q_px(*v) as u64);
        }
        for v in inst.clip {
            fnv_u64(&mut h, q_px(v) as u64);
        }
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
    structure_hash: String,
    paint_hash: String,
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
    for bytes in core_font_bytes() {
        rt.add_static_font(bytes);
    }
    rt.set_font_families(DEFAULT_SANS_STACK, DEFAULT_MONO_STACK);
    rt.set_system_reduced_motion(true);
}

#[derive(Clone, Copy)]
enum SceneKind {
    ControlsMatrix,
    DataAndDiff,
    VirtualSidebar,
}

impl SceneKind {
    const fn id(self) -> &'static str {
        match self {
            Self::ControlsMatrix => "controls_matrix",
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
    search: TextEdit,
}

impl SnapshotState {
    fn new(scene: SceneKind, spec: ThemeSpec, viewport_w: f32) -> Self {
        Self {
            scene,
            spec: spec.with_motion(MotionPref::Reduced, true),
            viewport_w,
            field: TextEdit::new("pi-pocket"),
            search: TextEdit::new("tokens"),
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
        .child(Keycap::new("⌘K").aria_label("Command K").build(ds));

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
    let mut rt = Runtime::new(
        SnapshotState::new(scene, spec.clone(), viewport.0),
        render_snapshot_scene,
        viewport,
        Env::new(true, scale),
    );
    configure_headless_runtime(&mut rt);
    rt.frame(0.0);
    rt.frame(0.05);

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
            "button" | "checkbox" | "switch" | "radio" | "textbox" | "searchbox"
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
    let tokens = resolve_theme(&spec).tokens;

    GoldenEntry {
        viewport: [viewport.0 as u32, viewport.1 as u32],
        scale_x100: (scale * 100.0).round() as u32,
        paint_size: [paint.size.0, paint.size.1],
        keyed_elements,
        instance_count: paint.instances.len(),
        structure_hash,
        paint_hash,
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

    // 3. Virtualized 502-row sticky-header sidebar across all 3 themes
    for (theme_id, base_spec) in &themes {
        let entry = capture_scene(
            SceneKind::VirtualSidebar,
            base_spec.clone(),
            (360.0, 560.0),
            1.0,
        );
        assert!(
            entry.keyed_elements < 60,
            "virtual_sidebar mounted too many keyed nodes ({}) out of 502 entries",
            entry.keyed_elements
        );
        entries.insert(
            format!("virtual_sidebar/{theme_id}/comfortable/360x560@1x"),
            entry,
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

    // Verify 2x HiDPI paint_at_scale doubles device pixels cleanly.
    let hidpi = &entries["data_and_diff/pocket-dark/compact/720x720@2x"];
    assert_eq!(hidpi.paint_size, [1440, 1440]);

    let actual = GoldenManifest {
        schema_version: 1,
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
