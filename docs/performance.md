# Desktop performance checks

These are local headless CPU timings at the commits shown below. They include the state update and Rune frame, not GPU completion, display latency or input-to-photon time. They are not a frame-rate guarantee. Run on an idle machine and compare the same build profile.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
cargo test --locked -p pp-desktop --bin pi-pocket-desktop -- \
  density_reflow_baseline perf_baseline --ignored --nocapture --test-threads=1
```

## Density changes

At 1280 × 800, rotate Comfortable → Compact → Tight every frame at a simulated 60 Hz. Discard 12 warm-up frames and measure 120. All times below are milliseconds, using the unoptimized test profile with optimized external dependencies.

| View | Original p95 / p99 | `c386e76` p95 / p99 | `c61d3f1` p95 / p99 | `0343e84` p95 / p99 |
|---|---:|---:|---:|---:|
| Session | 9.061 / 9.813 | 10.156 / 10.664 | 6.192 / 6.756 | 5.500 / 5.610 |
| Files inspector | 11.179 / 12.129 | 12.568 / 14.090 | 7.661 / 8.767 | 6.815 / 7.305 |
| Appearance | 20.862 / 22.074 | 23.187 / 24.100 | 13.088 / 13.983 | 10.544 / 11.379 |
| Extensions | 9.739 / 10.122 | 11.000 / 11.329 | 7.101 / 7.795 | 5.389 / 6.011 |
| Running board | 5.158 / 5.809 | 5.113 / 5.730 | 3.863 / 4.121 | 2.706 / 2.967 |

At `0343e84`, all 5 views beat the original baseline and measured below 12 ms p99 in this run. Reading the stable column removed a second layout pass. Each miniature desktop and palette strip now uses a single canvas. The strips removed 156 nodes, leaving 1,573 in Appearance, including the underlying conversation. The Settings rail now reuses its fixed layout when its visible inputs and search editor are unchanged. Palette and layout controls stay mounted for focus, accessibility and scroll-to-key.

For phase diagnostics, add `--features perf` before `--` in the command above. The optional build prints thread CPU percentiles by Rune phase. Nested phases overlap. Do not add them together or compare that instrumented build directly to the table.

## Streaming at `c61d3f1`

Each case sends a worker event and runs one frame with a fixed 1/60 s time step. Discard 20 warm-up frames and measure 300. All cases had zero committed transcript column and row rebuilds.

| Turns | Picker | p50 ms | p95 ms | p99 ms | Max ms |
|---:|---|---:|---:|---:|---:|
| 10 | Closed | 4.584 | 5.500 | 6.070 | 6.686 |
| 1,000 | Closed | 5.526 | 6.601 | 7.052 | 7.450 |
| 1,000 | Quick, 200 models | 6.513 | 7.679 | 8.026 | 8.493 |
| 1,000 | Compare, 200 models | 7.990 | 8.935 | 9.309 | 9.348 |

## Separate optimized measurement at `c61d3f1`

With only the desktop package at opt-level 1 (insert `--config 'profile.dev.package.pp-desktop.opt-level=1'` between `cargo` and `test`), Appearance measured 10.559 ms p95 and 10.958 ms p99. The other four views were at or below 5.900 ms p99. Compare was the slowest streaming case at 7.294 ms p99. This passes the 12 ms CPU target in this build only. It does not replace the same-profile comparison above.

## Structural checks

```sh
cargo test --locked -p pp-desktop --bin pi-pocket-desktop -- \
  density_reflow_tracks web_chrome_metrics picker_stream_tests t82_x97 t82_x184 --test-threads=1
```

The 126-case chrome matrix checks the Files, Design and PiP inspectors, Artifacts, launcher, Extensions and Appearance at 2 viewport sizes, 3 looks and 3 densities. It checks panel bounds, target size and horizontal overflow. A separate test checks column measures and reading leading. It does not compare screenshots or exercise every dialog. The streaming tests also check focus, selection, IME composition and scroll position. X-97 remains a CPU table paint-keep mismatch in the pinned Rune build. The canary and strict allowlist still detect the known signature and reject unknown lines.
