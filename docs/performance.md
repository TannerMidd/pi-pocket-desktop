# Desktop performance checks

These are local elapsed timings (`Instant`) of headless CPU work at the commits shown below. A scheduling delay counts toward the elapsed time. They include the state update and Rune frame, not GPU completion, display latency or input-to-photon time. They are not a frame-rate guarantee. Run on an idle machine and compare the same build profile.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
cargo test --locked -p pp-desktop --bin pi-pocket-desktop -- \
  density_reflow_baseline perf_baseline --ignored --nocapture --test-threads=1
```

Set `PP_DESKTOP_PERF_GATE=1` for a gate run on an idle machine. The ignored benchmarks then fail at or above 12 ms p99 in any view or stream. The streaming benchmark always rejects a committed transcript column or row rebuild.

## Density changes

At 1280 × 800, rotate Comfortable → Compact → Tight every frame at a simulated 60 Hz. Discard 12 warm-up frames and measure 120. All times below are milliseconds, using the unoptimized test profile with optimized external dependencies.

| View | Original p95 / p99 | `c386e76` p95 / p99 | `c61d3f1` p95 / p99 | `0343e84` p95 / p99 | `12e6231` p95 / p99 |
|---|---:|---:|---:|---:|---:|
| Session | 9.061 / 9.813 | 10.156 / 10.664 | 6.192 / 6.756 | 5.500 / 5.610 | 4.569 / 4.641 |
| Files inspector | 11.179 / 12.129 | 12.568 / 14.090 | 7.661 / 8.767 | 6.815 / 7.305 | 5.709 / 6.026 |
| Appearance | 20.862 / 22.074 | 23.187 / 24.100 | 13.088 / 13.983 | 10.544 / 11.379 | 9.610 / 9.707 |
| Extensions | 9.739 / 10.122 | 11.000 / 11.329 | 7.101 / 7.795 | 5.389 / 6.011 | 5.476 / 5.779 |
| Running board | 5.158 / 5.809 | 5.113 / 5.730 | 3.863 / 4.121 | 2.706 / 2.967 | 2.788 / 2.907 |

At `0343e84`, all 5 views beat the original baseline and measured below 12 ms p99 in this run. Reading the stable column removed a second layout pass. Each miniature desktop and palette strip now uses a single canvas. The strips removed 156 nodes, leaving 1,573 in Appearance, including the underlying conversation. The Settings rail now reuses its fixed layout when its visible inputs and search editor are unchanged. Palette and layout controls stay mounted for focus, accessibility and scroll-to-key.

At `e6b4977`, a later run measured 13.066 ms p99 in Appearance despite a p95 of 11.219 ms. At `12e6231`, a single flex row now holds the reorder and visibility controls. Only items with notes and palettes with a light badge need a second container for text. This removed another 102 nodes, down to 1,471. All 5 views measured below 12 ms p99.

The first strict gate with the shared sidebar, thumb, destructive actions and pinned lists failed in Appearance at 14.630 ms p99 (12.523 ms p95). The other 4 views and all 4 streams passed. At `e310421`, the Appearance segments and size presets draw their labels on the control itself. The size editor and palette grid reuse their trees until their inputs change. This removed 33 nodes and reduced solver visits from 742 to 711, without unmounting any controls. The same gate passed at 9.324 / 9.873 ms p95 / p99 in Appearance. Elapsed times vary with scheduling; the timing difference is not an estimate of the cost of 33 nodes.

For phase diagnostics, add `--features perf` before `--` in the command above. The optional build prints thread CPU percentiles by Rune phase. Nested phases overlap. Do not add them together or compare that instrumented build directly to the table.

## Streaming at `c61d3f1`

Each case sends a worker event and runs one frame with a fixed 1/60 s time step. Discard 20 warm-up frames and measure 300. All cases had zero committed transcript column and row rebuilds.

| Turns | Picker | p50 ms | p95 ms | p99 ms | Max ms |
|---:|---|---:|---:|---:|---:|
| 10 | Closed | 4.584 | 5.500 | 6.070 | 6.686 |
| 1,000 | Closed | 5.526 | 6.601 | 7.052 | 7.450 |
| 1,000 | Quick, 200 models | 6.513 | 7.679 | 8.026 | 8.493 |
| 1,000 | Compare, 200 models | 7.990 | 8.935 | 9.309 | 9.348 |

## Streaming at `12e6231`

The 4 cases below also had zero committed column and row rebuilds over 300 measured frames each.

| Turns | Picker | p50 ms | p95 ms | p99 ms | Max ms |
|---:|---|---:|---:|---:|---:|
| 10 | Closed | 3.784 | 4.852 | 5.066 | 5.270 |
| 1,000 | Closed | 4.764 | 5.252 | 5.351 | 5.562 |
| 1,000 | Quick, 200 models | 5.608 | 6.222 | 6.400 | 6.520 |
| 1,000 | Compare, 200 models | 6.848 | 7.643 | 8.102 | 8.700 |

## Strict gate at `8216a6f`

The unoptimized test build passed all 9 p99 checks. Each stream had 0 committed transcript column and row rebuilds in 300 frames. Quick and Compare used 1,000 turns. All 5 density cases were below their original p99.

| Case | p50 ms | p95 ms | p99 ms | Max ms |
|---|---:|---:|---:|---:|
| Session | 4.161 | 4.450 | 5.009 | 5.407 |
| Files inspector | 5.406 | 6.326 | 6.647 | 6.794 |
| Appearance | 8.952 | 9.971 | 11.057 | 11.464 |
| Extensions | 4.821 | 5.187 | 5.535 | 6.189 |
| Running board | 2.410 | 2.641 | 2.764 | 2.810 |
| Stream · 10 turns | 3.755 | 4.408 | 4.870 | 5.033 |
| Stream · 1,000 turns | 4.463 | 4.983 | 5.118 | 5.241 |
| Quick · 200 models | 5.511 | 6.014 | 6.137 | 6.445 |
| Compare · 200 models | 6.771 | 7.376 | 7.744 | 7.858 |

## Separate optimized measurement at `c61d3f1`

With only the desktop package at opt-level 1 (insert `--config 'profile.dev.package.pp-desktop.opt-level=1'` between `cargo` and `test`), Appearance measured 10.559 ms p95 and 10.958 ms p99. The other four views were at or below 5.900 ms p99. Compare was the slowest streaming case at 7.294 ms p99. This passes the 12 ms CPU target in this build only. It does not replace the same-profile comparison above.

## Structural checks

```sh
cargo test --locked -p pp-desktop --bin pi-pocket-desktop -- \
  density_reflow_tracks web_chrome_metrics wp40_a11y_whole_view picker_stream_tests t82_x97 t82_x184 --test-threads=1
```

The desktop structural goldens record 486 landmarks across 180 cases (10 views × 2 viewports × 3 palettes × 3 densities). The 3 palettes span 2 looks: Pocket (dark and light) and Lantern. They run with the CPU renderer, bundled fonts and reduced motion. Each line in `crates/pp-desktop/tests/goldens/desktop.txt` records keyed roles, half-point bounds, radius, sRGB fill and, where present, border and text metrics. They do not compare screenshots. The same cases check all mounted controls for the 7 tracked accessibility issues.

```sh
cargo test --locked -p pp-desktop --bin pi-pocket-desktop -- desktop_chrome_goldens --test-threads=1
```

For an intended change, set `PP_DESKTOP_UPDATE_GOLDENS=1` on that command, inspect the manifest diff, then run the comparison without the variable.

The 126-case chrome matrix checks the Files, Design and PiP inspectors, Artifacts, launcher, Extensions and Appearance at 2 viewport sizes, the same 3 palettes across 2 looks, and 3 densities. It checks panel bounds, target size, reorder geometry, horizontal overflow and all 7 tracked accessibility rules. The whole-view guard checks these rules without a prefix filter, including controls on another package’s surface. A separate test checks column measures and reading leading. It does not compare screenshots or exercise every dialog. See the [native style inventory](native-design.md) for remaining compatibility cases. The streaming tests also check focus, selection, IME composition and scroll position. X-97 remains a CPU table paint-keep mismatch in the pinned Rune build. The canary and strict allowlist still detect the known signature and reject unknown lines.
