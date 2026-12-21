# Astra Integration & API Mapping Guide (`pp-design` → `pp-desktop`)

This guide maps concrete `crates/pp-desktop` call sites onto `pp-design` APIs so Astra's vertical slice (**Composer → Anchored Model Picker → Dismiss**, plus `theme_kit.rs` and shared controls) can migrate incrementally with **one direction of dependency** and **zero duplicate state owners**.

> **Boundary rule:** `pp-design` is compile-time isolated from `DesktopState`, `pp-state`, `pp-protocol`, and `tokio`, and contains **zero `thread_local!` state**. Feature views own state, focus-return targets, drafts, and async generations; `pp-design` supplies pure tokens, layout math, motion policies, icons, a11y invariants, and state-free `El` builders generic over `S: 'static`.

---

## 1. `crates/pp-desktop/src/theme_kit.rs` → `pp_design::tokens` & `typography`

Keep `DesktopState`'s existing `Kit` access path (`kit.ext::<DesignTokens>()` or thin `PocketTokens` forwarding shim during migration) so there is never a second theme store.

| Current `pp-desktop/src/theme_kit.rs` | `pp-design` Target API | Migration Notes |
|---|---|---|
| `PocketPaletteSpec` (`:20`), `palette_spec_from_def` (`:522`), `palette_spec_from_palette` (`:547`) | `pp_design::PaletteSpec` + `PaletteSpec::apply_css_tokens` | Convert `pp_state::PaletteDef` → `pp_design::PaletteSpec` (including `--o-fg-light` / `fg_light`). Use `validate_css_overrides` in Appearance to list ignored / web-only tokens. |
| `PocketTokens` (`:164`), `web_accent` (`:480`), `ensure_contrast` (`:403`), `contrasting_ink` (`:378`), `mix` (`:437`) | `pp_design::DesignTokens` via `resolve_tokens(&ThemeSpec)` / `resolve_theme(&ThemeSpec)` | Fixes Pocket radii (`9/10/12/14`, tiled `16`, sheet/float `16`), Pocket tonal planes (`--desk`..`--sheet` + `--lip`), tiled `window_tiled` border (`6%`) & `--window-ring`, and Lantern flat-at-rest elevation. |
| `build_kit` (`:870`), `build_kit_cached_stamped` (`:822`), `CACHE` `thread_local!` (`:824`) | `pp_design::resolve_theme(&ThemeSpec)` returning `ResolvedTheme { tokens, kit, chrome_key, content_hash }` | Cache `Arc<ResolvedTheme>` on window/app state keyed by `ThemeSpec::content_hash()` (removes `CACHE` `thread_local!`). `build_kit` attaches `DesignTokens` via `Kit::with_ext`. |
| `SYSTEM_LIGHT` `thread_local!` (`:675`), `follow_system_scheme` (`:685`), `system_light()` (`:691`) | Explicit `ThemeSpec { mode, system_is_light: !cx.system_dark(), .. }` | Pass `system_is_light` from Rune `cx.system_dark()` into `ThemeSpec` at root render. Unlocks independent multi-window/tab schemes without cross-window bleed. |
| `tooltip_look` (`:308`), `scroll_bar_style` (`:328`) | `pp_design::tooltip_look(k, t)`, `pp_design::scroll_bar_style(t)` / `scroll_bar_style_on(t, backdrop)` / `scroll_bar_thumb(t)` | Direct drop-in replacements taking `(&Kit, &DesignTokens)` / `(&DesignTokens)`. `scroll_bar_style(t)` resolves `border.hair_2` in Rune's active blend space (`rune::theme::for_blend`) against `surface.pane` (or `backdrop` via `scroll_bar_style_on`), removing desktop's `.thumb(PocketTokens::hair_strong)` override. |
| `ThemeFonts` (`:698`), `follow_theme_fonts` (`:787`), `main.rs::app_fonts` (`rune_theme_opencode::FAMILIES`) | `pp_design::typography::{CORE_FONT_ASSETS, OPTIONAL_FONT_ASSETS, core_font_bytes, all_font_bytes, DEFAULT_FAMILIES, FontConfig}` | Register `all_font_bytes()` (all 10 SIL OFL 1.1 faces: Geist, JetBrains Mono + Italic, Fira Code VF, Iosevka) and set `DEFAULT_FAMILIES`. Gate `FontConfig::resolve(...)` calls on changed `(theme_sans, theme_mono, ligature_pref, theme_ligatures)` inputs instead of rebuilding strings in `poll`. |
| `DesktopState::theme_memo_key()` (`app_state/mod.rs:1870`) | `ChromeThemeKey`, `ReadingThemeKey` (`ResolvedTheme::reading_key`), `MotionKey` | Pass `chrome_key` to rail/sidebar/topbar/tabs/status-line; pass `reading_key(font_size, col_width)` only to transcript/composer/diffs so code-copy or thinking toggles do not rebuild window chrome. |

### Minimal Root Construction Pattern

```rust
let spec = ThemeSpec {
    palette: to_palette_spec(&s.active_palette),
    look: to_look(s.app.look),
    mode: to_mode(s.app.scheme),
    system_is_light: !cx.system_dark(),
    density: to_density(s.app.density),
    motion_pref: to_motion_pref(s.app.motion),
    system_reduced_motion: cx.system_reduced_motion(),
    tiled: s.app.tiling,
    stamp: s.theme_stamp.clone(),
};
let resolved = resolve_theme(&spec); // cache by spec.content_hash() on WindowUiState
let ds = Ds::from_resolved(&resolved);
```

---

## 2. Shared Controls & `widgets.rs` Consolidation

Retire `ui/sheets_settings/widgets.rs` (and the 6 sibling `widgets.rs` modules) behind thin temporary forwarding adapters under `ui/controls/{action,field,choice,row}.rs`, deleting each adapter as its last caller migrates.

| Legacy `ui/sheets_settings/widgets.rs` (and `ui/modal.rs`) | `pp-design` Primitive / Helper | Notes & Invariants |
|---|---|---|
| `kit_focus_ring` (`:9`), `kit_focus_ring_inset` (`:18`) | `a11y::{focus_ring, focus_ring_inset}` | Enforces mandatory `2px` `accent.focus_ring`, never zeroed by themes. |
| `sheet_button` (`:29`), `sheet_button_tx` (`:52`), `primary_btn` (`:567`), `secondary_btn` (`:615`), `compact_btn` (`:692`), `*_icon_btn*` (`:589..756`) | `Button::new(...).variant(...).size(...).availability(...).build_tx(ds, ...)` and `IconButton` | Eliminates `modal.rs -> sheets_settings::widgets` inversion; encodes `Enabled / Disabled / Blocked(reason) / Busy` cleanly and guarantees `>= 24×24pt` targets (drives `BUDGET_OTHER` `SmallTarget`s to 0). |
| `sheet_toggle` (`:77`), `sheet_toggle_tx` (`:88`), `sheet_toggle_inset` (`:108`), `toggle_row` (`:317`), `settings_toggle_row` (`:433`) | `Toggle`, `Switch`, `Checkbox` | `Switch` uses `MotionPolicy::apply_switch_thumb` retargetable spring; `Checkbox` supports `indeterminate`; all enforce `>= 24pt` target height. |
| `segmented_container` (`:242`), `segment_item` (`:252`), `settings_segment_row` (`:501`) | `SegmentedControl::new(key, label, items, selected)` | Built-in `role="radiogroup"` + horizontal roving arrow keys (`roving_key_step`) + Pocket `surface.raised` thumb with `--lip`. |
| `section_card` (`:156`), `settings_hairline_card` (`:413`) | `SectionCard`, `Card` (`Flat` / `Raised`), `Well` | Honors global `SpacingScale` (`Comfortable` / `Compact` / `Tight`) and Pocket/Lantern elevation. |
| `settings_group_heading` (`:373`) | `StickyGroupHeader` | Static (`role="heading"`) or collapsible (`expanded`) with `sticky_top(0.0)` and `attention` warning tint. |
| `badge_pill` (`:537`), `badge_pill_icon` (`:546`), `choice_pill` (`:290`) | `Badge`, `BadgeTone` (incl. `BadgeTone::Link`), `StatusDot`, `TagChip`, `Keycap` | WCAG-calibrated inks (`>= 4.5:1`) on both soft and solid tones (including `BadgeTone::Link` for blue/link-colored pills without custom desktop adapters). |
| `metric_tile` (`:204`), `progress_bar` (`:228`) | `MetricTile`, `ProgressBar` (`determinate` / `indeterminate`) | Emits native `role="progressbar"` + `range_value` and accessible metric summaries. |
| `modal_shell` (`:139`), `modal_header` (`:143`), `ui/modal.rs::{shell, workspace_shell}` | `ModalShell`, `WorkspaceShell`, `sheet_header` | Opaque panel from frame 0, independent scrim fade, single exit owner, focus trap, zero idle wakes (`next_wake() == None` within `0.65s`). |
| `ui/icons.rs` static SVGs | `pp_design::icons::{IconId, IconSize, svg}` | All 80+ Lucide 24×24 icons including `web/ui.js` 0.36.10 parity (`Play`, `Pause`, `Undo`, `Collapse`, `Download`, `Wheel`, etc.) and `MORE` dot-scaling. |

---

## 3. Composer & Dock (`crates/pp-desktop/src/ui/composer/**`)

Target Astra Stage 1 vertical slice: keep `TextEdit` / `headless::EditActs` and IME preedit guards in `ui/composer/mod.rs` and `app_state/composer/inline.rs`; consume `pp-design` for geometry, elevation, dock budgeting, popups, and controls.

| Current `ui/composer/**` Site | `pp-design` API | Behavioral Improvement |
|---|---|---|
| `composer/mod.rs:81-82` (hardcoded `max_w(860.0)` / `max_w(1200.0)`) and `transcript/mod.rs:332` | `layout::ColumnMetrics::compute(t.look, width_pref, avail_w, text_size)` | Single shared pane-relative width formula matching Pocket `clamp(720, 72%, 1000)`, Lantern `clamp(36*text+56, 64%, 1080)` (composer `-8`), Wide `clamp(720, 92%, 1600)` (composer `+48`), and Full `100%`. |
| `composer/mod.rs:209` (ad-hoc `box_shadow` and hardcoded `14.0` radius) | `t.elevation.lift.apply(box_el.fill(t.surface.field).radius(t.radius.sheet))` | Exact Pocket `--field` + `--shadow` + `--lip` (`16pt`) and Lantern flat hairline (`12pt`) with zero `backdrop_blur`. |
| `composer/mod.rs:48,387,519` (`DISMISS_DISABLED` `thread_local!`, `dismiss_icon_button`) | `IconButton::new(...).availability(if busy { Availability::Disabled } else { Availability::Enabled })` | Removes `DISMISS_DISABLED` `thread_local!`; passes explicit `Availability` from state. |
| `composer/bars/queue.rs`, `composer/trust_bar.rs`, `boards/team_bar.rs`, `peeks` (P-045) | `layout::fit_dock(&DockInput)` → `DockLayout` | Pure port of `web/dock.js`: 45% share, `<30%` bar compaction, `<25%` dock cap, queue folding to waiting count, expanded queued-message reach, waiting approval reach under `short_dock`, and fine-pointer `peek_editor_limit`. |
| `composer/autocomplete.rs` (slash `/` and `@` mention popup, 0.36.8 `#622`) | `layout::fit_composer_popup(room_above_box)` + `Popover` + `ListRow` | Measures out-of-flow room (`>= 112pt` threshold) before switching floating vs inline, eliminating short-pane oscillation. |
| `composer/toolbar.rs`, `composer/mode.rs`, `composer/more.rs` | `Button`, `IconButton`, `Badge`, `Keycap`, `ContextMenu` | Consistent `>= 24×24pt` hit targets, focus rings, tooltips, and density-scaled spacing. |

---

## 4. Model Picker (`crates/pp-desktop/src/ui/overlays/model_picker.rs` & `quick.rs`)

Target Astra Stage 1 vertical slice + `†681` (PiP floating quick picker with search & favorites):

| Current `ui/overlays/model_picker*` Site | `pp-design` API | Migration Notes |
|---|---|---|
| `quick.rs:50` (`menu`, anchored from composer model chip or floating PiP) | `Popover::new(key, "Choose model", open).placement(Placement::TopStart).build(ds, trigger, content, &mut layer, on_close)` | Anchored `elevation.pop` surface with `t.motion.apply_popover`, Escape/outside dismiss, and focus return to the trigger chip (preserving composer caret & draft). |
| `quick.rs` search input + `model_picker.rs` filter bar (`MODEL_SEARCH_AT = 8`) | `SearchField::new("mp-search", &mp.query).placeholder("Search models…")` | Built-in `role="searchbox"`, leading `IconId::Search`, accessible `>= 24pt` clear `IconButton`, and `focus_ring`. |
| `model_picker.rs:1965` (`render_row`) & `:2402` (`render_sticky_strip`) | `VirtualList` + `GroupedListIndex` + `StickyGroupHeader` + `ListRow` | Virtualizes Favorites / Providers / Available sections with `O(viewport)` mounted rows, sticky provider headers (unpinned mode), and `roving_key_step` / `attach_roving_keys` keyboard selection. **Note:** pinned virtual lists (`pinned_index(Some(i))` via `build_with_state`) explicitly omit `sticky_headers` because Rune's `virtual_sticky_headers` cannot span the `before` / `pinned` / `after` slice split; use an unpinned `VirtualList` when sticky headers are needed, or render non-sticky inline headers when row pinning is active. |
| `model_picker.rs:2760` (`push_model_picker`) | `WorkspaceShell` (or `ModalShell`) + `sheet_header` | Opaque from frame 0, focus trap + return, single exit owner. |
| `model_picker.rs:1399` (`render_reasoning_section`) | `SegmentedControl` | Keyboard-roving reasoning effort selector (`Off / Low / Medium / High`). |
| `model_picker.rs:1661` (`render_headroom`) | `ProgressBar` + `MetricTile` | Replaces ad-hoc meter/card markup with accessible `role="progressbar"` and tabular metric tiles. |
| `model_picker.rs:1534` (`render_sign_in_notice`), `:2180` (`render_empty_state`), `:1849` (`render_actions`) | `Banner`, `EmptyState`, `Button` (`Availability::Blocked` for viewer role) | Standardizes loading / empty / failed / viewer-blocked states. |

---

## 5. Additional Direct Consumers (Stage 2–3)

- **Diff Viewer & Changes Inspector (`ui/markdown/diff.rs`, `ui/inspector/changes/**`):** Consume `DiffFrame` (`DiffLayoutMode::Auto` switches Unified ↔ Split at `DIFF_SPLIT_MIN_WIDTH = 880pt`) and `Table` (for Markdown & Usage tables, replacing ad-hoc border/scroll code).
- **Sidebar Sessions (`ui/sidebar/**`):** Consume `VirtualList` (with optional `.scroll_backdrop(t.surface.panel)`) + `GroupedListIndex` + `StickyGroupHeader` + `ListRow` + `SearchField` + `SegmentedControl` + `TypeScale::chrome().status` (`TypeScale::sidebar_status()`, `11.5/14 sans w500`, sized so status words like `"Working"` fit inside a `220pt` sidebar row alongside the `48pt` minimum title width) (removing `sidebar_limit` "+40" pagination, local `STATUS_FONT`, and `SELECTION_TRACK` `thread_local!`).
- **Design System Inspector (`ui/design/system.rs`):** Consume `VirtualList` + `Table` + `MetricTile` to remove the 48-color / 40-token caps (`†699`).

---

## 6. Recommended Incremental Migration Sequence

1. **Wire `pp-design` into `pp-desktop/Cargo.toml`:** Add `pp-design = { path = "../pp-design" }` and switch `main.rs` default font registration to `pp_design::typography::{all_font_bytes, DEFAULT_FAMILIES}`.
2. **Bridge `theme_kit.rs`:** Delegate token/Kit resolution to `pp_design::resolve_theme(&ThemeSpec)` while keeping `PocketTokens` as a thin forwarding struct until callers adopt `Ds<'a>` directly.
3. **Land Astra Stage 1 Vertical Slice:** Migrate `ui/composer/mod.rs` (column width, elevation, dock budget, popup placement) + `ui/overlays/model_picker/quick.rs` (`Popover`, `SearchField`, `VirtualList`, `StickyGroupHeader`, `ListRow`, `Button`), and verify under streaming load with `a11y_budget_tests` and `paint_keep_tests`.
4. **Retire `widgets.rs` One Directory Per PR:** Move `sheets_settings/widgets.rs` helpers onto `pp-design` forwarding shims, migrate `overlays`, `sheets_settings`, `sheets_tools`, `sheets_extensions`, `inspector`, and `design` one PR at a time, deleting each `widgets.rs` with its final caller.
5. **Enforce CI Gates:** Keep `cargo test -p pp-design` (including `tokens_and_contrast` and `golden_snapshots`) running alongside `pp-desktop`'s `a11y_budget_tests` (ratcheted to `0` in `BUDGET_OTHER`) and `paint_keep_tests`.

---

## 7. Astra Parity Audit Resolutions (from `ds-astra` @ `c386e76`)

The following gaps observed during Astra's Stage 1 adoption (`ui/controls.rs`, `ui/composer/**`, `ui/overlays/model_picker/**`, `ui/modal.rs`, `ui/motion.rs`, `ui/transcript/wells.rs`) are now resolved natively in `pp-design`:

- **`ui/controls.rs` (`Action`, `choice`, `switch_track`, `check_mark`, `badge`, `editor_style`):**
  - `Button`: added `ButtonVariant::DangerSoft` (`.danger_soft()`), `.trailing_icon(IconId)`, `.tooltip(...)`, and `.truncate_label(bool)` (default `false`); optional `.shortcut(...)` hints resolve an opaque secondary ink calibrated to `>= 4.5:1` WCAG AA across rest/hover/press fills on every variant (preserving softer hierarchy when contrast headroom permits). When `.truncate_label(true)` is enabled, the outer row shrinks within `max_w_full()` (`>= 24pt` target floor), only the visible label elides with `…` (with automatic `help_when_truncated` expansion tooltip unless an explicit `.tooltip(...)` or `Availability::Blocked` reason is set), while leading/trailing icons, shortcut text, and the full untruncated accessible name remain intact.
  - `Toggle`: fixed `ControlSize::Sm` to use `ds.ty.small_medium` (removing `ds.ty.ui_medium` mutation workaround), and added `.aria_label`, `.description`, `.tooltip`, `.inset_ring`, `.truncate_label(bool)` (default `false`; shrinks within `max_w_full()` while keeping the leading icon and full accessible name intact, with automatic `help_when_truncated` when no explicit `.tooltip(...)` is set), and `.build_tx`.
  - `Switch::track_visual` & `Checkbox::indicator_visual`: decorative `a11y_hidden` affordances for full-row toggles/checklists that own a single Tab stop.
  - `Badge`: added `BadgeTone::Link` (plus `BadgeTone::badge_colors(&DesignTokens, bool)`, pure `BadgeTone::badge_colors_for_blend(&DesignTokens, bool, bool)`, and `StatusDot::new(BadgeTone::Link)`), `.key(...)`, `.icon(IconId)`, `.aria_label(...)`, `.tooltip(...)`, and `.truncate_label(bool)` (default `false`; shrinks within `max_w_full()` / `min_w(0.0)` while keeping the `11.5pt` icon and full untruncated accessible text intact, with automatic `help_when_truncated` when no explicit `.tooltip(...)` is set).
    - **`BadgeTone::Link` dual-blend-space contract (removes custom link-badge adapters):** Soft mode authors `accent.link` at `14%` alpha fill and `42%` alpha hairline border and resolves in Rune's active blend space (`rune::theme::blends_srgb()`; pure equivalent `BadgeTone::badge_colors_for_blend(tokens, solid, blends_srgb)`). Under sRGB blending (`blends_srgb == true`), those authored translucent colors are emitted directly; under linear-light blending (`blends_srgb == false`), both fill and border are alpha-compensated via `rune::theme::srgb_equivalent(..., tokens.surface.pane)` so dark themes do not wash out in linear light. In **both** sRGB and linear-light blend spaces (using `tokens::{composite_over_linear, composite_over_for_blend, contrast_over_linear, contrast_over_for_blend}`), foreground ink is calibrated via `ensure_contrast_on_all` to guarantee WCAG 2.1 AA (`>= 4.5:1`) against the actual blend-space-composited badge fill on `pane`, `panel`, `card`, `card_2`, `sheet`, `code_bg`, and `raised` across Pocket Dark (slate-blue ink, distinct from warm coral `BadgeTone::Accent`), Pocket Light, Lantern, all built-in/adversarial palettes, and all densities (`Comfortable` / `Compact` / `Tight`). Solid mode (`.solid(true)`) renders opaque `accent.link` fill with `tokens.ink_on(accent.link)` (`>= 4.5:1` in both blend spaces).
    - **Interaction & a11y semantics:** `Badge` itself is non-interactive (not focusable, no click handler). Explicit `.tooltip(...)` keeps the full badge label (or `.aria_label(...)`) as the accessible name and exposes the tooltip as `aria-description`. When a link badge must be clickable/focusable, wrap `Badge::new(...).tone(BadgeTone::Link).build(ds)` with `a11y::ensure_hit_target` (`>= 24×24pt`), `a11y::focus_ring` (`2px` `accent.focus_ring`), and `rune_kit::headless::Button` (`.label(full_label)`, `.press_on_return(true)`, `.role("link")` or `"button"`). For truncated wrapped badges, keep `.description(...)` on `headless::Button` so the inner badge's `help_when_truncated` hover expansion remains unshadowed; for untruncated wrapped badges with a custom hover tooltip, put `.help(...)` on the wrapper and `.a11y_hidden()` on the inner `Badge`.
  - `a11y::editor_text_style(TextStyle)`: clamps editable line height to `>= 24pt` (`MIN_HIT_TARGET`) without changing font size or outer shell padding; applied by default in `TextField` and `SearchField`.
- **`ui/overlays/model_picker/{quick,catalog}.rs`:**
  - `ListRow`: added `.listbox_option(true)` (emits `role="option"` + `aria-selected` instead of `aria-checked`), `.aria_label`, `.tooltip`, `.tab_index`, and `.build_tx`.
  - `VirtualList`: added `.pinned_index(Option<usize>)` + `build_with_state(...)` (keeps the active keyboard-roving target eagerly mounted between `before`/`after` virtual slices, includes slice `start` in `virtual_rows_version`, applies `row_key(state, pinned)` directly to the pinned element, and preserves global 1-based `aria-posinset`/`aria-setsize` across all slices) and `.inline(true)` (mounts virtual rows directly inside an ancestor scroll viewport). **Limitation:** pinned virtual lists explicitly omit `sticky_headers` (`VirtualList::sticky_headers_active()` returns `false` while an in-bounds pin is active); use an unpinned `VirtualList` when sticky section headers are required, or render section headers inline without sticky pinning.
- **`ui/composer/mod.rs` & `ui/transcript/wells.rs`:**
  - `Card`: honors explicit `0.0` padding/gap, plus `.flush()` and `.radius(...)`.
  - `Well`: added `.flush(bool)`, `.radius(...)`, `.footer(El)`, and `.omission_footer(hidden, unit)`.
- **`ui/modal.rs`, `ui/motion.rs`, `ui/icons.rs`, `theme_kit.rs`, `ui/sidebar/row.rs`:**
  - `ModalShell` & `WorkspaceShell`: added `.focus_return(key)`; added `sheet_header_with_actions` and `sheet_footer`.
  - `MotionPolicy`: `apply_layer` now uses finite `exit_tween()` (`T_EXIT`) in Fluid mode (no spring tail delaying unmount); added `exit_tween()`, `meter_anim()`, `fold_growth()`, and `apply_loaded(el)`.
  - `IconId`: added `ChevronUp` (`CHEVRON_UP`) and `Upload` (`UPLOAD`).
  - `TypeScale`: added `status` (`TypeScale::sidebar_status()`, `11.5/14 sans w500`) for compact sidebar status labels (`"Working"` fits at `220pt` sidebar width) without altering existing `TypeScale` roles or contrast metrics.
  - `scroll_bar_style`: resolves its resting thumb (`border.hair_2`) through Rune's active blend space (`rune::theme::for_blend`) via `scroll_bar_thumb(t)` / `scroll_bar_thumb_on(t, backdrop)` / `scroll_bar_thumb_for_blend(t, backdrop, blends_srgb)` and `scroll_bar_style_on(t, backdrop)` (with `VirtualList::scroll_backdrop(Color)`), removing desktop's manual `.thumb(...)` color override.
