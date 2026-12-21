# Desktop performance checks

These are local headless CPU timings at `c61d3f1`. They include the state update and Rune frame, not GPU completion, display latency or input-to-photon time. They are not a frame-rate guarantee. Run on an idle machine and compare the same build profile.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
cargo test --locked -p pp-desktop --bin pi-pocket-desktop -- \
  density_reflow_baseline perf_baseline --ignored --nocapture --test-threads=1
```

## Density changes

At 1280 × 800, rotate Comfortable → Compact → Tight every frame at a simulated 60 Hz. Discard 12 warm-up frames and measure 120. All times below are milliseconds, using the unoptimized test profile with optimized external dependencies.

| View | Original p95 / p99 | `c386e76` p95 / p99 | `c61d3f1` p95 / p99 |
|---|---:|---:|---:|
| Session | 9.061 / 9.813 | 10.156 / 10.664 | 6.192 / 6.756 |
| Files inspector | 11.179 / 12.129 | 12.568 / 14.090 | 7.661 / 8.767 |
| Appearance | 20.862 / 22.074 | 23.187 / 24.100 | 13.088 / 13.983 |
| Extensions | 9.739 / 10.122 | 11.000 / 11.329 | 7.101 / 7.795 |
| Running board | 5.158 / 5.809 | 5.113 / 5.730 | 3.863 / 4.121 |

All five beat the original baseline. **Appearance still exceeds the 12 ms p99 target.** Reading the stable column instead of moving Markdown boxes removed a second layout pass. One canvas per miniature desktop reduced decorative nodes. Appearance still lays out 1,729 nodes, including the underlying conversation. Palette and layout controls stay mounted for focus, accessibility and scroll-to-key.

## Streaming

Each case sends a worker event and runs one frame with a fixed 1/60 s time step. Discard 20 warm-up frames and measure 300. All cases had zero committed transcript column and row rebuilds.

| Turns | Picker | p50 ms | p95 ms | p99 ms | Max ms |
|---:|---|---:|---:|---:|---:|
| 10 | Closed | 4.584 | 5.500 | 6.070 | 6.686 |
| 1,000 | Closed | 5.526 | 6.601 | 7.052 | 7.450 |
| 1,000 | Quick, 200 models | 6.513 | 7.679 | 8.026 | 8.493 |
| 1,000 | Compare, 200 models | 7.990 | 8.935 | 9.309 | 9.348 |

## Separate optimized measurement

With only the desktop package at opt-level 1 (insert `--config 'profile.dev.package.pp-desktop.opt-level=1'` between `cargo` and `test`), Appearance measured 10.559 ms p95 and 10.958 ms p99. The other four views were at or below 5.900 ms p99. Compare was the slowest streaming case at 7.294 ms p99. This passes the 12 ms CPU target in this build only. It does not replace the same-profile comparison above.

## Structural checks

```sh
cargo test --locked -p pp-desktop --bin pi-pocket-desktop -- \
  density_reflow_tracks web_chrome_metrics picker_stream_tests t82_x97 t82_x184 --test-threads=1
```

The matrix checks column measures, text leading, controls, insets and horizontal overflow in selected desktop surfaces. It does not compare screenshots or exercise every dialog. The streaming tests also check focus, selection, IME composition and scroll position. X-97 remains a CPU table paint-keep mismatch in the pinned Rune build. The canary and strict allowlist still detect the known signature and reject unknown lines.
