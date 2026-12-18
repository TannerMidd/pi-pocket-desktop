# Build from source

## Prerequisites

- Rust stable, 1.85 or newer (the crates use edition 2024), and git.
- [Rune](https://github.com/anomalyco/rune) comes from its GitHub repository at a pinned commit (see `crates/pp-desktop/Cargo.toml`). Cargo fetches it.
- Debian or Ubuntu: the libraries that CI installs:

  ```sh
  sudo apt-get install -y --no-install-recommends \
    pkg-config libxkbcommon-dev libwayland-dev libvulkan-dev \
    libfontconfig1-dev libfreetype6-dev libdbus-1-dev libasound2-dev
  ```

- macOS: Xcode Command Line Tools. Windows: the MSVC build tools.
- Windows: the release builds link the C runtime statically, so they need no Visual C++ Redistributable. A source build does that only when you set `CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=-C target-feature=+crt-static` before `cargo build`.

## Build and run

```sh
git clone https://github.com/TannerMidd/pi-pocket-desktop.git
cd pi-pocket-desktop
cargo run --release -p pp-desktop        # connect to a server, or start one
cargo run -p pp-desktop -- --demo        # built-in demo data, no server
```

A source build has no bundled Node.js or server. To start its own server, it uses Node.js 22.19 or newer on your `PATH` and a `pi-pocket` install that it finds, or it installs them. To use a server that runs already, start Pi Pocket first (`npx pi-pocket`).

On Linux, `./scripts/bundle.sh` builds the release archive in `dist/` (it needs `patchelf` and `libatomic1` for the bundled Node.js), and `./scripts/install.sh` installs a source build for your user. Both take `--help`.

## Tests

The commands that CI runs:

```sh
cargo check --locked -p pp-desktop --bin pi-pocket-desktop
cargo clippy --locked -p pp-protocol -p pp-state -p pp-desktop --features pp-desktop/dev-tooling --no-deps --all-targets -- -D warnings
cargo test --locked --workspace --features pp-desktop/dev-tooling
```

## Crates

| Crate | What it does |
|---|---|
| `crates/pp-protocol` | Wire types, the REST and event-stream client, server discovery in `~/.pi-pocket`, and the start and stop of the local server and its Node.js. |
| `crates/pp-state` | App state without UI: the streaming transcript reducer, preferences, palettes, and the launcher. |
| `crates/pp-desktop` | The `pi-pocket-desktop` binary: the Rune UI and an async worker that talks to the server over HTTP. |

The server is the Pi Pocket server from npm, unchanged.
