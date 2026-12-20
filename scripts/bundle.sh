#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

NODE_VERSION="26.13.1"
NODE_SHA256_LINUX_X64="5c063e46bab0fbc1c17cc445d7ff129cbdcd0471be6ed83b6ab864f8143bc864"
NODE_SHA256_LINUX_ARM64="89e1853138db51e8b82d3e98ba9c0d3f2956a28e5e55ea1b7e12d25aae92d5dd"

# The Pi Pocket server release this app is tested with. It must equal TESTED_SERVER_VERSION in
# crates/pp-protocol/src/compat.rs (a unit test checks it). Never install pi-pocket at "latest".
PI_POCKET_SERVER_VERSION="0.36.4"
PI_POCKET_SERVER_SPEC="pi-pocket@$PI_POCKET_SERVER_VERSION"
LOCAL_SERVER="${PI_POCKET_REPO:-}"
FORCE_NPM=0
ALLOW_UNTESTED_SERVER=0
SKIP_BUILD=0
SKIP_NODE=0
TARGET_ARCH="$(uname -m)"
OUT_TARBALL=""

usage() {
    cat <<'EOF'
Usage: bundle.sh [OPTIONS]

Build the release binary and package a self-contained Pi Pocket Desktop release
archive including pinned Node.js v26.13.1 + the tested Pi Pocket server release
(PI_POCKET_SERVER_VERSION in this script) into dist/pi-pocket-desktop-linux-<arch>.tar.gz.

Options:
  --arch <arch>          Target architecture (x86_64|aarch64|x64|arm64; default: host uname -m)
  --local-server <path>  Stage server/ via `npm pack` from a local pi-pocket checkout
                         (its version must be the tested release; also PI_POCKET_REPO).
                         Without it, an npm failure is an error.
  --npm                  Force staging server/ via `npm install pi-pocket@<tested release>`
  --allow-untested-server
                         Allow a --local-server checkout of another version (not for releases)
  --skip-build           Reuse existing target/release/pi-pocket-desktop binary
  --skip-node            Do not bundle Node.js v26.13.1 (use system node/npm to stage server)
  --out <path>           Output .tar.gz path (default: dist/pi-pocket-desktop-linux-<arch>.tar.gz)
  -h, --help             Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --arch)
            [[ $# -ge 2 ]] || { echo "Error: --arch requires a value" >&2; exit 1; }
            TARGET_ARCH="$2"
            shift 2
            ;;
        --local-server)
            [[ $# -ge 2 ]] || { echo "Error: --local-server requires a path" >&2; exit 1; }
            LOCAL_SERVER="$2"
            shift 2
            ;;
        --npm)
            FORCE_NPM=1
            shift
            ;;
        --allow-untested-server)
            ALLOW_UNTESTED_SERVER=1
            shift
            ;;
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --skip-node)
            SKIP_NODE=1
            shift
            ;;
        --out)
            [[ $# -ge 2 ]] || { echo "Error: --out requires a path" >&2; exit 1; }
            OUT_TARBALL="$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Error: unknown option '$1'" >&2
            usage >&2
            exit 1
            ;;
    esac
done

case "$TARGET_ARCH" in
    x86_64|x64|amd64)
        UNAME_ARCH="x86_64"
        NODE_ARCH="x64"
        NODE_SHA256="$NODE_SHA256_LINUX_X64"
        ;;
    aarch64|arm64)
        UNAME_ARCH="aarch64"
        NODE_ARCH="arm64"
        NODE_SHA256="$NODE_SHA256_LINUX_ARM64"
        ;;
    *)
        echo "Error: unsupported Linux architecture '$TARGET_ARCH' (expected x86_64 or aarch64)" >&2
        exit 1
        ;;
esac

HOST_ARCH="$(uname -m)"
if [[ -z "$OUT_TARBALL" ]]; then
    OUT_TARBALL="$REPO_ROOT/dist/pi-pocket-desktop-linux-$UNAME_ARCH.tar.gz"
fi

compute_sha256() {
    local file="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$file" | awk '{print $1}'
    else
        echo "Error: sha256sum (or shasum) is required to verify Node.js checksums" >&2
        exit 1
    fi
}

# Prints the "version" field of <dir>/package.json (empty when it is missing).
package_version() {
    local pkg="$1/package.json"
    [[ -f "$pkg" ]] || return 0
    sed -n 's/^[[:space:]]*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$pkg" | head -n 1
}

# Fails unless <dir> holds the tested server release (or --allow-untested-server is set).
require_tested_server() {
    local dir="$1" what="$2" found
    found="$(package_version "$dir")"
    if [[ "$found" == "$PI_POCKET_SERVER_VERSION" ]]; then
        return 0
    fi
    if [[ "$ALLOW_UNTESTED_SERVER" -eq 1 ]]; then
        echo "Warning: $what is pi-pocket ${found:-<unknown version>}, not the tested $PI_POCKET_SERVER_VERSION" >&2
        return 0
    fi
    echo "Error: $what is pi-pocket ${found:-<unknown version>}; this app is tested with $PI_POCKET_SERVER_VERSION (use --allow-untested-server to override)" >&2
    return 1
}

BIN_SRC="$REPO_ROOT/target/release/pi-pocket-desktop"
if [[ "$SKIP_BUILD" -eq 0 || ! -f "$BIN_SRC" ]]; then
    echo "==> Building pi-pocket-desktop (--release)…"
    # Built without `--features dev-tooling` so Rune's inspect socket stays out of releases (SEC-03).
    cargo build --locked --release --manifest-path "$REPO_ROOT/Cargo.toml" -p pp-desktop --bin pi-pocket-desktop
fi

if [[ ! -f "$BIN_SRC" ]]; then
    echo "Error: release binary not found at $BIN_SRC" >&2
    exit 1
fi

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/pi-pocket-bundle.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

BUNDLE_NAME="pi-pocket-desktop-linux-$UNAME_ARCH"
STAGE_DIR="$TMP_DIR/$BUNDLE_NAME"
NPM_CACHE_DIR="$TMP_DIR/npm-cache"
mkdir -p "$STAGE_DIR/server" "$STAGE_DIR/assets" "$NPM_CACHE_DIR"

install -Dm755 "$BIN_SRC" "$STAGE_DIR/pi-pocket-desktop"
install -Dm644 "$REPO_ROOT/assets/pi-pocket-desktop.svg" "$STAGE_DIR/assets/pi-pocket-desktop.svg"
install -Dm755 "$REPO_ROOT/scripts/install.sh" "$STAGE_DIR/install.sh"
# The app's licence and the licences of what it ships (scripts/notices.sh); Node.js keeps
# node/LICENSE and each npm package of the server keeps its own licence file.
install -Dm644 "$REPO_ROOT/LICENSE" "$STAGE_DIR/LICENSE"
install -Dm644 "$REPO_ROOT/THIRD-PARTY-NOTICES" "$STAGE_DIR/THIRD-PARTY-NOTICES"

BUNDLED_NODE_BIN=""
BUNDLED_NPM_CLI=""

if [[ "$SKIP_NODE" -eq 0 ]]; then
    CACHE_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/pi-pocket-desktop/downloads"
    mkdir -p "$CACHE_DIR"

    NODE_STEM="node-v$NODE_VERSION-linux-$NODE_ARCH"
    NODE_URL="https://nodejs.org/dist/v$NODE_VERSION/$NODE_STEM.tar.xz"
    NODE_TARBALL="$CACHE_DIR/$NODE_STEM.tar.xz"

    need_download=1
    if [[ -f "$NODE_TARBALL" ]]; then
        actual_sha="$(compute_sha256 "$NODE_TARBALL")"
        if [[ "$actual_sha" == "$NODE_SHA256" ]]; then
            echo "==> Reusing cached Node.js v$NODE_VERSION ($NODE_ARCH): $NODE_TARBALL"
            need_download=0
        else
            echo "--> Cached $NODE_TARBALL has unexpected SHA-256 ($actual_sha); re-downloading…"
            rm -f "$NODE_TARBALL"
        fi
    fi

    if [[ "$need_download" -eq 1 ]]; then
        echo "==> Downloading Node.js v$NODE_VERSION ($NODE_ARCH) from $NODE_URL…"
        part_file="$NODE_TARBALL.part.$$"
        curl --fail --silent --show-error --location --retry 5 --retry-all-errors --retry-delay 10 --proto '=https' --tlsv1.2 \
            -o "$part_file" "$NODE_URL"
        actual_sha="$(compute_sha256 "$part_file")"
        if [[ "$actual_sha" != "$NODE_SHA256" ]]; then
            rm -f "$part_file"
            echo "Error: SHA-256 mismatch for $NODE_URL" >&2
            echo "  expected: $NODE_SHA256" >&2
            echo "  actual:   $actual_sha" >&2
            exit 1
        fi
        mv -f "$part_file" "$NODE_TARBALL"
        echo "    Verified SHA-256: $actual_sha"
    fi

    echo "==> Extracting Node.js v$NODE_VERSION into bundle…"
    NODE_EXTRACT_DIR="$TMP_DIR/node-extract"
    mkdir -p "$NODE_EXTRACT_DIR"
    tar -xJf "$NODE_TARBALL" -C "$NODE_EXTRACT_DIR"
    if [[ ! -x "$NODE_EXTRACT_DIR/$NODE_STEM/bin/node" ]]; then
        echo "Error: extracted archive missing $NODE_STEM/bin/node" >&2
        exit 1
    fi

    mv "$NODE_EXTRACT_DIR/$NODE_STEM" "$STAGE_DIR/node"
    # Trim headers and docs while keeping bin/node, bin/npm, bin/npx, lib/node_modules/npm, and LICENSE.
    rm -rf "$STAGE_DIR/node/include" "$STAGE_DIR/node/share/doc"

    # The official Node.js binary needs libatomic.so.1, which minimal systems (Ubuntu 24.04
    # minimal, Fedora 41) do not have. Ship the build host's copy in node/lib and point only node
    # at it with RUNPATH, so that the server's child processes do not inherit a library path.
    # scripts/package-appimage.sh does the same for the AppImage.
    case "$UNAME_ARCH" in
        x86_64) LIBATOMIC_ABI="libc6,x86-64" ;;
        aarch64) LIBATOMIC_ABI="libc6,AArch64" ;;
    esac
    LIBATOMIC="$(ldconfig -p | awk -v abi="($LIBATOMIC_ABI)" '$1 == "libatomic.so.1" && $2 == abi { print $NF; exit }')"
    if [[ -z "$LIBATOMIC" ]]; then
        echo "Error: libatomic.so.1 ($LIBATOMIC_ABI) is not on the build host (install libatomic1)" >&2
        exit 1
    fi
    if ! command -v patchelf >/dev/null 2>&1; then
        echo "Error: patchelf is required to point the bundled node at node/lib" >&2
        exit 1
    fi
    install -Dm644 "$(readlink -f "$LIBATOMIC")" "$STAGE_DIR/node/lib/libatomic.so.1"
    # shellcheck disable=SC2016 # $ORIGIN is for the dynamic loader, not the shell.
    patchelf --set-rpath '$ORIGIN/../lib' "$STAGE_DIR/node/bin/node"
    if [[ -f /usr/share/doc/libatomic1/copyright ]]; then
        install -Dm644 /usr/share/doc/libatomic1/copyright "$STAGE_DIR/node/LICENSE.libatomic"
    else
        echo "libatomic.so.1 is part of GCC: GPL-3.0-or-later WITH GCC-exception-3.1 (https://gcc.gnu.org/onlinedocs/libstdc++/manual/license.html). Source: https://gcc.gnu.org/" \
            >"$STAGE_DIR/node/LICENSE.libatomic"
    fi
    echo "    Bundled $(readlink -f "$LIBATOMIC") as node/lib/libatomic.so.1 (RUNPATH \$ORIGIN/../lib)"

    BUNDLED_NODE_BIN="$STAGE_DIR/node/bin/node"
    BUNDLED_NPM_CLI="$STAGE_DIR/node/lib/node_modules/npm/bin/npm-cli.js"

    if [[ ! -f "$BUNDLED_NPM_CLI" ]]; then
        echo "Error: bundled Node.js is missing $BUNDLED_NPM_CLI" >&2
        exit 1
    fi

    if [[ "$UNAME_ARCH" == "$HOST_ARCH" ]]; then
        bundled_ver="$("$BUNDLED_NODE_BIN" --version)"
        if [[ "$bundled_ver" != "v$NODE_VERSION" ]]; then
            echo "Error: bundled node --version returned '$bundled_ver', expected 'v$NODE_VERSION'" >&2
            exit 1
        fi
        echo "    Verified bundled Node.js: $bundled_ver"
    else
        echo "    Staged cross-arch Node.js v$NODE_VERSION ($UNAME_ARCH on $HOST_ARCH host)"
    fi
fi

# Prefer executing bundled Node + npm (no host Node required when targeting host arch).
run_npm() {
    if [[ -n "$BUNDLED_NODE_BIN" && "$UNAME_ARCH" == "$HOST_ARCH" ]]; then
        PATH="$STAGE_DIR/node/bin:$PATH" \
            NPM_CONFIG_CACHE="$NPM_CACHE_DIR" \
            NPM_CONFIG_UPDATE_NOTIFIER=false \
            "$BUNDLED_NODE_BIN" "$BUNDLED_NPM_CLI" "$@"
    else
        if ! command -v node >/dev/null 2>&1 || ! command -v npm >/dev/null 2>&1; then
            echo "Error: system Node.js (>= 22.19) and npm are required when --skip-node or cross-arch is used" >&2
            exit 1
        fi
        NPM_CONFIG_CACHE="$NPM_CACHE_DIR" \
            NPM_CONFIG_UPDATE_NOTIFIER=false \
            npm "$@"
    fi
}

stage_from_local_pack() {
    local src_repo="$1"
    require_tested_server "$src_repo" "local checkout $src_repo" || exit 1
    echo "==> Packing local Pi Pocket server from $src_repo…"
    local pack_dir="$TMP_DIR/pack"
    mkdir -p "$pack_dir"
    local tarball_name
    tarball_name="$(cd "$src_repo" && run_npm pack --silent --pack-destination "$pack_dir" | tail -n 1)"
    local tarball_path="$pack_dir/$tarball_name"
    if [[ ! -f "$tarball_path" ]]; then
        echo "Error: npm pack did not produce expected tarball at $tarball_path" >&2
        exit 1
    fi
    run_npm install --global --prefix "$STAGE_DIR/server" --omit=dev --ignore-scripts --no-audit --no-fund "$tarball_path"
}

if [[ "$FORCE_NPM" -eq 0 && -n "$LOCAL_SERVER" ]]; then
    stage_from_local_pack "$LOCAL_SERVER"
else
    echo "==> Staging Pi Pocket server via npm ($PI_POCKET_SERVER_SPEC)…"
    if ! run_npm install --global --prefix "$STAGE_DIR/server" --omit=dev --ignore-scripts --no-audit --no-fund "$PI_POCKET_SERVER_SPEC"; then
        echo "Error: failed to install $PI_POCKET_SERVER_SPEC from the npm registry." >&2
        echo "       To bundle a local checkout instead, pass --local-server <path> explicitly." >&2
        exit 1
    fi
fi

if [[ ! -f "$STAGE_DIR/server/lib/node_modules/pi-pocket/bin/pi-pocket.js" ]]; then
    echo "Error: staged server is missing server/lib/node_modules/pi-pocket/bin/pi-pocket.js" >&2
    exit 1
fi
require_tested_server "$STAGE_DIR/server/lib/node_modules/pi-pocket" "the staged server" || exit 1
echo "    Staged Pi Pocket server $(package_version "$STAGE_DIR/server/lib/node_modules/pi-pocket")"

if [[ "$SKIP_NODE" -eq 0 && "$UNAME_ARCH" == "$HOST_ARCH" ]]; then
    final_ver="$("$STAGE_DIR/node/bin/node" --version)"
    if [[ "$final_ver" != "v$NODE_VERSION" ]]; then
        echo "Error: final bundled node --version check failed ('$final_ver')" >&2
        exit 1
    fi
fi

mkdir -p "$(dirname "$OUT_TARBALL")"
echo "==> Creating archive $OUT_TARBALL…"
tar -czf "$OUT_TARBALL" -C "$TMP_DIR" "$BUNDLE_NAME"

ls -lh "$OUT_TARBALL"
echo "==> Bundle ready: $OUT_TARBALL"
