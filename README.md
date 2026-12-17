# Pi Pocket Desktop (Rust + Rune)

Native, GPU-accelerated cross-platform desktop client for **Pi Pocket**, built in Rust with [`anomalyco/rune`](https://github.com/anomalyco/rune) (`wgpu` / Vulkan / Metal / DX12) while keeping **Pi Durable** and the Pi Pocket Node server completely untouched.

Ships as a **self-contained bundle** (native binary + SHA-256 verified pinned Node.js `v26.13.1` + Pi Pocket server in global npm prefix layout) so it runs out of the box with zero system prerequisites and supports in-app **Menu → Update Pi Pocket**.

## Highlights

- **Full Pi Pocket Web Feature Parity:** Live streaming Markdown + syntax highlighting + Mermaid diagrams, inline Pocket Surfaces (`ui` tool), Team Bar & Subagents/Family Boards, Virtual Antigravity TUI Terminal (`Steps`/`Raw`, inline git diffs, steering), Native **Design Studio** (`pocket-design` canvas preview, versions, comments, design system swatches, lint checks, exports), Background Jobs with live ANSI output, Changes & Unified/Split Diff viewer, Files & Code preview, Live Peeks, People/Chat/Notes/Pins, Extensions & Community Gallery, Providers & OAuth, Auto-Compact & Budgets, Hooks & Schedules, and Live Browser viewport.
- **Native Performance:** ~10.5× lower RAM than browser tabs, ~10× faster p50 / ~220× faster p95 session switching, zero-layout 240fps GPU ghost split-line pane resizing, and sub-millisecond typing CPU.
- **14 Built-in Palettes + Live Omarchy Theme Follow:** OKLab WCAG AA contrast-verified dark, light, and warm lantern palettes.
- **Cross-Platform:** Native builds for Linux (Wayland/X11 + Vulkan), macOS (AppKit + Metal), and Windows (Win32 + GPU).

## Workspace Layout

```
crates/
├── pp-protocol/   # Serde wire types, ~/.pi-pocket auto-discovery, bundled Node v26.13.1 &
│                  # --desktop server bootstrapper, full REST + SSE client
├── pp-state/      # UI-agnostic AppState, UTF-16-safe streaming delta reducer,
│                  # Pocket Surfaces expression engine, 14 palettes, command launcher
└── pp-desktop/    # Native Rune GPU desktop app (`pi-pocket-desktop`) + Tokio async bridge
scripts/
├── bundle.sh      # Builds self-contained Linux .tar.gz (binary + Node v26.13.1 + Pi Pocket server)
└── install.sh     # Installs binary, bundled Node, Pi Pocket server, icon & XDG .desktop entry
```

## Quick Start

### Install from a Self-Contained Release Bundle (Linux)
```sh
sha256sum --ignore-missing -c SHA256SUMS   # SHA256SUMS is a release asset
tar -xzf pi-pocket-desktop-linux-x86_64.tar.gz
cd pi-pocket-desktop-linux-x86_64
./install.sh
pi-pocket-desktop
```

### Build & Run from Source
```sh
# Connect to an existing local Pi Pocket server (or auto-bootstrap Node + server on first launch)
cargo run --release -p pp-desktop

# Build a self-contained Linux release tarball
./scripts/bundle.sh

# Launch interactive offline demo mode
cargo run -p pp-desktop -- --demo chat
```

## Testing

```sh
# Strict clippy + full offline workspace & headless Rune UI tests
cargo clippy -p pp-protocol -p pp-state -p pp-desktop --no-deps --all-targets -- -D warnings
cargo test --workspace
```

## Keyboard Shortcuts

- `Ctrl/Cmd+K`: Command Palette (`>` actions, `@` sessions, `#` live-preview themes)
- `Ctrl/Cmd+B`: Fold / unfold sidebar to Places Rail
- `Ctrl/Cmd+\`: Toggle dual-pane split workspace
- `Alt+1..9`: Jump directly to workspace sessions 1–9
- `Alt+↑` / `Alt+↓`: Previous / next session
- `Alt+N`: New session (folder browser & git worktree)
- `Alt+E`: Changes & Git Diff inspector
- `Alt+P`: Live Peeks inspector
- `Alt+T`: Cycle thinking visibility (`Off` / `Folded` / `Open`)
- `Esc Esc`: Stop active Pi turn
- `?`: Keyboard shortcuts cheatsheet
