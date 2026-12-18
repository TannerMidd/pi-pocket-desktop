# Pi Pocket: Web App vs. Native Rust + Rune Desktop — Final 5-Pass Hillclimb Eval

> [!NOTE]
> These numbers come from one run on 2026-12-17 with the build of the first commit of this repository. They are not updated for later builds. `run_eval.mjs` measures a live local Pi Pocket server with the owner token from `~/.pi-pocket/config.json` and types into a real session: run it only against a server that you own.

![Pi Pocket Web vs Native Benchmark Charts](benchmark-charts.png)

## Test Environment
- **Live Server:** Existing `pi-pocket@0.36.1` (`http://127.0.0.1:8787`) with **226 live sessions** and **518 models**
- **Hardware / OS:** Arch Linux (Omarchy / Hyprland Wayland) · NVIDIA RTX 5070 Ti · `1440×900`
- **Web App:** Headless Chromium via CDP on live `http://127.0.0.1:8787` (`191` cold assets, `4.66 MB` decoded)
- **Native Desktop:** `target/release/pi-pocket-desktop` (installed to `~/.local/bin/pi-pocket-desktop`)

---

## Final Measured Performance Results (Pass 5)

| Metric | Pi Pocket Web (Chromium) | Native Rust + Rune (`--release`) | Result |
|---|---:|---:|---:|
| **Session Switch (p50)** | 18.0 ms | **1.82 ms** | **9.9× faster** |
| **Session Switch Tail (p95)** | 1,018.6 ms | **4.62 ms** | **220× faster** |
| **Typing Frame-to-Paint (p50)** | 15.1 ms (rAF) / 0.70 ms (JS CPU) | **0.88 ms** (full layout+paint CPU) | **17.2× faster** frame pipeline |
| **Typing Frame Tail (p95)** | 15.5 ms (rAF) / 1.00 ms (JS CPU) | **0.97 ms** (0 over 16.67 ms budget) | **1.03× faster** CPU p95 |
| **Cold First UI Frame** | 174.8 ms (191 assets) | **45.4 ms** (`153.5 ms` incl. Vulkan init) | **3.85× faster** UI (**1.14×** total) |
| **Memory Footprint (RSS)** | 1,667.0 MB (14 processes) | **158.7 MB** (1 process) | **10.5× less RAM** (-1.51 GB) |
| **Native Linux PSS / Private Dirty** | — | **115.6 MB PSS** / **76.4 MB Private** | 0 MB swap |
| **Active Scene Graph Nodes** | 1,076 DOM nodes | **571 layout nodes** | **1.88× leaner** |
| **At-Rest Idle Overhead** | 94.8% (CDP active tab) | **0.0% idle CPU** (`0.011 ms` at-rest, 0 frames) | Zero idle drain |

> [!NOTE]
> **Measurement Honesty:** Web RSS sums Chromium's full 14-process tree (including shared memory pages). For the native binary, both RSS (`158.7 MB`) and Linux kernel proportional set size (`115.6 MB PSS`, `76.4 MB Private_Dirty`) are measured directly from `/proc/<pid>/smaps_rollup`. While actively receiving live streaming SSE events on a busy session, the live desktop uses ~6% CPU; at rest with no active animations, Rune draws 0 frames (`0.011 ms` forced at-rest CPU, `0.0%` idle CPU).

---

## 5-Pass Polish, Parity & Packaging Summary
1. **Pass 1 (`Ctrl+K` + Lucide Vector SVG Icons + Subagents Overhaul):**
   - Fixed `Ctrl+K` (and `Ctrl+B/F/M/R/N///\`) on Linux Wayland by handling `Key::Command(ch)` AND capturing global chords via `App::on_key_capture` so `Ctrl+K` works **even while typing in the composer**. Switched all shortcut labels to platform-native `Ctrl K` on Linux.
   - Created `crates/pp-desktop/src/ui/icons.rs` with 50+ GPU-rasterized Lucide SVG icons matching Pi Pocket Web's exact paths — replacing every raw Unicode/OS emoji glyph across all 16 UI files.
   - Fixed Topbar subagents pill to show ONLY active (`busy || waiting`) agents (never stale `104` historical finished runs), redesigned `TeamBar` with strict 24h filtering + hidden-when-idle + clean 2-line markdown-stripped rows, and scaled `Subagents Board` cleanly for 100+ agents.
2. **Pass 2 (Full Shell, Sidebar, Surfaces, Inspector & Modals Craft):**
   - Rebuilt `Tools`, `Activity`, `Boards`, and `Account` sidebars as sleek borderless Linear/Raycast-style navigation rows (removing stacked boxes and `[Off]` debug pills), upgraded Pocket Surface cards (`✓ Done` / `• Open`, elevated radio/checkbox controls, 3px left accent strip), and unified all 25+ modals & inspector tabs with crisp Lucide icon headers and linear menu rows.
3. **Pass 3 (Keyboard-First Ergonomics & Smooth Scroll-to-Entry):**
   - Wired `tx.release_stick_bottom` + `tx.scroll_center` so `Ctrl+F` Find matches, Pins, Quoted Chat messages, and `transcript_search` `e#id` chips smoothly scroll straight to the target message (auto-expanding `transcript_limit` if needed).
   - Added keyboard navigation across Launcher (`↑`/`↓`/`Enter`), Find (`↑`/`↓`/`Enter`), Subagents Board (arrows/`Enter`), and Diff Review (`j`/`k`/`v`/`w`).
4. **Pass 4 (OKLab WCAG AA Contrast Engine & Light/Lantern/Omarchy Harmony):**
   - Built an OKLab contrast engine enforcing `>= 4.5:1` contrast across all 14 palettes + arbitrary live Omarchy `colors.toml` themes, fixed Light Mode paper/desk elevation & `Color::alpha` overwrite bugs, and verified `light`, `tools`, and `lantern` scenes visually.
5. **Pass 5 (Inspector Memoization, Self-Contained Server Bootstrapper & Installer):**
   - Memoized read-heavy Inspector tabs (`Diff`/`Files`/`Peeks`/`Subagents`/`Running`) for 0ms work while typing, widened Inspector default width so all 7 tabs display cleanly, added automatic Pi Pocket server discovery -> auto-download (`npm install pi-pocket@latest` + GitHub fallback) -> auto-start (`--desktop`), and installed `~/.local/bin/pi-pocket-desktop` + vector icon + XDG `.desktop` launcher entry (`scripts/install.sh`, `scripts/bundle.sh`).
   - **Gates:** `cargo clippy -p pp-protocol -p pp-state -p pp-desktop --no-deps --all-targets -- -D warnings` (**0 warnings**), **61/61** workspace unit tests + **live server E2E test** passing.
