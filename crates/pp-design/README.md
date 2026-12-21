# `pp-design`

Lean, state-free native Rust design-system foundation for Pi Pocket Desktop.

## Boundaries

- **Compile-time isolation:** Zero dependencies on `DesktopState`, `pp-state`, `pp-protocol`, or `tokio`.
- **Zero `thread_local!` state:** Theme resolution (`resolve_theme`), font configuration (`FontConfig`), and motion policy (`MotionPolicy`) are pure functions of explicit inputs, safe for parallel tests and multi-window architectures.
- **No `backdrop_blur`:** Matches Pi Pocket Web's tonal planes, 1px specular `--lip`, and analytical shadows (`--shadow` / `--pop`) to preserve 60Hz/120Hz frame budgets.

## Modules

- `tokens`: Semantic tokens mirroring Pi Pocket Web Theme API 1 (`THEME_API = 1`, all 108 canonical CSS tokens including `--o-fg-light` and `--window-ring`), Pocket/Lantern/Base radii, OKLab/OKLCH surface & accent derivation, built-in `web/themes.js` palettes, `ThemeMode` (`Auto` / `Light` / `Dark`), WCAG 2.1 AA contrast solver (`>= 4.5:1` text, `>= 3.0:1` UI/focus/syntax), `rune_kit::Kit` builder, and split invalidation keys (`ChromeThemeKey`, `ReadingThemeKey`, `MotionKey`).
- `typography`: Chrome and scaled conversation `TypeScale` roles (including Pocket `0.87×` vs Lantern `5/6` code scaling), `10..=32pt` half-point reading quantization, `FontConfig` comma-separated family stack & ligature resolution, and bundled SIL OFL 1.1 WOFF2 font contracts (`Geist`, `JetBrains Mono`, plus optional `Fira Code` and `Iosevka`).
- `motion`: Web-aligned Hyprland/Fluid curves and durations, `MotionPref` / `MotionPolicy` (including `fold_spring` and Fluid layout-morph gating), single-exit-owner overlay helpers, and `RetargetableSpring` backed by `rune_motion::Animated<f32>`.
- `layout`: Responsive `ColumnMetrics` (Pocket, Lantern, Wide, Full), `TextFlow` (`fluid` / `flow`), sidebar width clamping, out-of-flow composer popup placement (`fit_composer_popup`), and deterministic `fit_dock` height-budgeting (`web/dock.js` / P-045).
- `icons`: Semantic `IconId` registry (80+ 24×24 Lucide geometries aligned with `web/ui.js` 0.36.10, `1.85` stroke, single-segment dot capsules for crisp 11–13pt rendering at 1×) with accessible names and `IconSize`.
- `a11y`: WCAG 2.2 AA `>= 24pt` hit-target helpers, mandatory `2px` focus rings, roving keyboard navigation (`roving_key_step`, `attach_roving_keys`), live regions, and accessible name normalization.
- `primitives`: Cohesive, state-free UI primitives generic over `S: 'static` (`Button`, `IconButton`, `Toggle`, `Switch`, `Checkbox`, `SegmentedControl`, `TextField`, `TextArea`, `SearchField`, `Keycap`, `Card`, `SectionCard`, `Well`, `Badge`, `StatusDot`, `TagChip`, `Banner`, `EmptyState`, `ModalShell`, `WorkspaceShell`, `Popover`, `ContextMenu`, `Toast`, `ListRow`, `StickyGroupHeader`, `VirtualList`, `GroupedListIndex`, `Table`, `MetricTile`, `ProgressBar`, `DiffFrame`).

## Integration & Golden Tests

- **Astra integration mapping:** See `docs/ASTRA-INTEGRATION.md` for exact `pp-desktop` call-site mappings (`theme_kit.rs`, `widgets.rs`, composer, model picker, diff/tables, sidebar) and incremental migration steps.
- **Deterministic headless golden snapshots:** `tests/golden_snapshots.rs` renders 48 primitive/data/virtualized scenes across `Pocket Dark`, `Pocket Light`, `Lantern`, all 3 densities, and `1×`/`2×` scales using an isolated `TextSystem` (`bundled_fonts(false)`, `system_fonts(false)`) with only bundled SIL OFL 1.1 WOFF2 fonts on `RendererKind::Cpu` and pinned `FontSmoothing::Off`, verifying a kind-aware, platform-neutral semantic paint digest (`schema_version: 4`, per-kind primitive counts across all 14 Rune `Kind`s, hashing visible softness/cutouts/affine/perspective/filtered glyph mask span `uv.zw`/element-shader `logical_size` & texture crop span `atlas_uv.zw` fields and ignoring only nonvisual atlas origin/page/rasterizer/cache metadata), zero `a11y_audit` issues, zero `paint_keep_mismatches`, zero `backdrop_filters`, zero horizontal overflows, and exact match against `tests/goldens/manifest.json`.

## Font Provenance & Licenses

All bundled font binaries live in `assets/fonts/` under SIL Open Font License 1.1 with full provenance and SHA-256 digests in `assets/fonts/SOURCES.md` (collected into `THIRD-PARTY-NOTICES` via `scripts/notices.sh`):

- **Geist** (`Pocket Sans`) — SIL Open Font License 1.1 (`assets/fonts/Geist-OFL.txt`)
- **JetBrains Mono** (`Pocket Mono`, upright & italic) — SIL Open Font License 1.1 (`assets/fonts/JetBrainsMono-OFL.txt`)
- **Fira Code VF** & **Iosevka** (optional theme families) — SIL Open Font License 1.1 (`assets/fonts/FiraCode-OFL.txt`, `assets/fonts/Iosevka-OFL.txt`)
- *Note:* `NerdFontsSymbolsMono.woff2` is intentionally omitted because its upstream Font Logos set is marked unlicensed in Nerd Fonts v3.5.1.
