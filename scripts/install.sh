#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

NODE_VERSION="26.15.1"
NODE_SHA256_LINUX_X64="382e7f8a496c242fcfa2063d23d7904cb5b0629a6cb059e26548f047511e41ae"
NODE_SHA256_LINUX_ARM64="47740c479c839dec174bfffccda8207540211c4d33031759fa168472f2fa6420"

# The Pi Pocket server release this app is tested with: the file is beside this script in a release
# archive, and one folder up in a checkout. Never install pi-pocket at "latest".
VERSION_DIR="$SCRIPT_DIR"
[[ -f "$VERSION_DIR/SERVER_VERSION" ]] || VERSION_DIR="$SCRIPT_DIR/.."
PI_POCKET_SERVER_VERSION="$(cat "$VERSION_DIR/SERVER_VERSION")"
PI_POCKET_SERVER_SPEC="pi-pocket@$PI_POCKET_SERVER_VERSION"

BUNDLE_DIR=""
LOCAL_SERVER=""
SKIP_NODE=0
SKIP_SERVER=0
NO_BUILD=0

BIN_DIR="${PI_POCKET_BIN_DIR:-$HOME/.local/bin}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
NODE_DIR="${PI_POCKET_NODE_DIR:-$DATA_HOME/pi-pocket-desktop/node}"
SERVER_DIR="${PI_POCKET_SERVER_DIR:-$DATA_HOME/pi-pocket-desktop/server}"
ICON_DIR="$DATA_HOME/icons/hicolor/scalable/apps"
APP_DIR="$DATA_HOME/applications"
DEFAULT_NODE_DIR="$DATA_HOME/pi-pocket-desktop/node"
DEFAULT_SERVER_DIR="$DATA_HOME/pi-pocket-desktop/server"
PI_POCKET_DATA_DIR="${PI_POCKET_DIR:-$HOME/.pi-pocket}"
MANAGED_MARKER=".pi-pocket-desktop-managed"

usage() {
    cat <<'EOF'
Usage: install.sh [OPTIONS]

Install Pi Pocket Desktop (native Rust + Rune), its self-contained Node.js
runtime, local Pi Pocket server runtime (the tested release, the version
in SERVER_VERSION), vector icon, and XDG desktop entry.

Options:
  --bundle-dir <dir>         Install from an extracted release bundle directory
  --use-local-server <path>  Link a local Pi Pocket checkout into the managed server dir
  --skip-node                Skip installing/syncing the managed Node.js runtime
  --skip-server              Install binary, icon, and .desktop entry without updating server
  --no-build                 Use existing target/release/pi-pocket-desktop without rebuilding
  -h, --help                 Show this help message

Environment overrides:
  PI_POCKET_BIN_DIR          Binary install directory (default: ~/.local/bin)
  PI_POCKET_NODE_DIR         Managed Node.js directory (default: $XDG_DATA_HOME/pi-pocket-desktop/node)
  PI_POCKET_SERVER_DIR       Managed server directory (default: $XDG_DATA_HOME/pi-pocket-desktop/server)
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --bundle-dir)
            [[ $# -ge 2 ]] || { echo "Error: --bundle-dir requires a path" >&2; exit 1; }
            BUNDLE_DIR="$2"
            shift 2
            ;;
        --use-local-server)
            [[ $# -ge 2 ]] || { echo "Error: --use-local-server requires a path" >&2; exit 1; }
            LOCAL_SERVER="$2"
            shift 2
            ;;
        --skip-node)
            SKIP_NODE=1
            shift
            ;;
        --skip-server)
            SKIP_SERVER=1
            shift
            ;;
        --no-build)
            NO_BUILD=1
            shift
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

# Prints the "version" field of <dir>/package.json (empty when it is missing).
package_version() {
    local pkg="$1/package.json"
    [[ -f "$pkg" ]] || return 0
    sed -n 's/^[[:space:]]*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$pkg" | head -n 1
}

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

resolve_path() {
    if command -v realpath >/dev/null 2>&1; then
        realpath -m -- "$1"
    else
        local dir base
        dir="$(dirname -- "$1")"
        base="$(basename -- "$1")"
        if [[ -d "$dir" ]]; then
            printf '%s/%s\n' "$(cd "$dir" && pwd -P)" "$base"
        else
            printf '%s\n' "$1"
        fi
    fi
}

path_is_within() {
    local child="$1" parent="$2"
    [[ "$child" == "$parent" || "$child" == "$parent"/* ]]
}

# Refuse to delete or mirror into a folder that the installer does not own.
guard_managed_dir() {
    local label="$1" dir="$2" default_dir="$3"
    local abs home data
    abs="$(resolve_path "$dir")"
    home="$(resolve_path "$HOME")"
    data="$(resolve_path "$PI_POCKET_DATA_DIR")"

    if [[ -z "$abs" || "$abs" == "/" || "$abs" == "$home" ]]; then
        echo "Error: refusing to use $label folder '$dir' (it is / or \$HOME)" >&2
        exit 1
    fi
    if path_is_within "$abs" "$data" || path_is_within "$data" "$abs"; then
        echo "Error: refusing to use $label folder '$dir': it overlaps the Pi Pocket data folder '$PI_POCKET_DATA_DIR'" >&2
        exit 1
    fi
    if path_is_within "$home" "$abs"; then
        echo "Error: refusing to use $label folder '$dir': it contains \$HOME" >&2
        exit 1
    fi
    if [[ -L "$dir" || ! -e "$dir" ]]; then
        return 0
    fi
    if [[ ! -d "$dir" ]]; then
        echo "Error: $label path '$dir' exists and is not a folder" >&2
        exit 1
    fi
    if [[ "$abs" == "$(resolve_path "$default_dir")" || -e "$dir/$MANAGED_MARKER" ]]; then
        return 0
    fi
    if [[ -n "$(ls -A -- "$dir")" ]]; then
        echo "Error: refusing to replace $label folder '$dir': it is not empty and has no $MANAGED_MARKER marker" >&2
        exit 1
    fi
}

mark_managed_dir() {
    local dir="$1"
    if [[ -d "$dir" && ! -L "$dir" ]]; then
        : >"$dir/$MANAGED_MARKER"
    fi
}

node_version_ok() {
    local node_bin="$1"
    [[ -x "$node_bin" ]] || return 1
    local raw
    raw="$("$node_bin" --version 2>/dev/null || true)"
    raw="${raw#v}"
    raw="${raw#V}"
    local major="${raw%%.*}"
    local rest="${raw#*.}"
    local minor="${rest%%.*}"
    [[ "$major" =~ ^[0-9]+$ && "$minor" =~ ^[0-9]+$ ]] || return 1
    if (( major > 22 )) || (( major == 22 && minor >= 19 )); then
        return 0
    fi
    return 1
}

install_managed_node() {
    local host_arch node_arch expected_sha
    host_arch="$(uname -m)"
    case "$host_arch" in
        x86_64|amd64)
            node_arch="x64"
            expected_sha="$NODE_SHA256_LINUX_X64"
            ;;
        aarch64|arm64)
            node_arch="arm64"
            expected_sha="$NODE_SHA256_LINUX_ARM64"
            ;;
        *)
            echo "Error: automatic Node.js v$NODE_VERSION install is only supported on Linux x86_64/aarch64 (detected $host_arch)" >&2
            exit 1
            ;;
    esac

    local cache_dir="${XDG_CACHE_HOME:-$HOME/.cache}/pi-pocket-desktop/downloads"
    mkdir -p "$cache_dir"

    local node_stem="node-v$NODE_VERSION-linux-$node_arch"
    local node_url="https://nodejs.org/dist/v$NODE_VERSION/$node_stem.tar.xz"
    local node_tarball="$cache_dir/$node_stem.tar.xz"

    local need_download=1
    if [[ -f "$node_tarball" ]]; then
        local actual_sha
        actual_sha="$(compute_sha256 "$node_tarball")"
        if [[ "$actual_sha" == "$expected_sha" ]]; then
            echo "--> Reusing cached Node.js v$NODE_VERSION ($node_arch): $node_tarball"
            need_download=0
        else
            rm -f "$node_tarball"
        fi
    fi

    if [[ "$need_download" -eq 1 ]]; then
        if ! command -v curl >/dev/null 2>&1; then
            echo "Error: curl is required to download Node.js v$NODE_VERSION" >&2
            exit 1
        fi
        echo "--> Downloading Node.js v$NODE_VERSION ($node_arch)…"
        local part_file="$node_tarball.part.$$"
        curl --fail --silent --show-error --location --retry 3 --proto '=https' --tlsv1.2 \
            -o "$part_file" "$node_url"
        local actual_sha
        actual_sha="$(compute_sha256 "$part_file")"
        if [[ "$actual_sha" != "$expected_sha" ]]; then
            rm -f "$part_file"
            echo "Error: SHA-256 mismatch for $node_url (expected $expected_sha, got $actual_sha)" >&2
            exit 1
        fi
        mv -f "$part_file" "$node_tarball"
        echo "    Verified SHA-256: $actual_sha"
    fi

    local parent_dir
    parent_dir="$(dirname "$NODE_DIR")"
    mkdir -p "$parent_dir"

    local stage_dir
    stage_dir="$(mktemp -d "$parent_dir/.node-install.XXXXXX")"
    trap 'rm -rf "$stage_dir"' RETURN

    echo "--> Extracting Node.js v$NODE_VERSION into $NODE_DIR…"
    tar -xJf "$node_tarball" -C "$stage_dir"
    if [[ ! -x "$stage_dir/$node_stem/bin/node" ]]; then
        echo "Error: extracted Node.js archive missing $node_stem/bin/node" >&2
        exit 1
    fi
    rm -rf "$stage_dir/$node_stem/include" "$stage_dir/$node_stem/share/doc"

    if [[ -L "$NODE_DIR" ]]; then
        rm -f "$NODE_DIR"
    elif [[ -e "$NODE_DIR" ]]; then
        mv "$NODE_DIR" "$stage_dir/previous-node"
    fi
    mv "$stage_dir/$node_stem" "$NODE_DIR"
    mark_managed_dir "$NODE_DIR"
    echo "    Installed managed Node.js: $NODE_DIR/bin/node ($("$NODE_DIR/bin/node" --version))"
}

run_npm_for_node() {
    local node_bin="$1"
    shift
    local node_bin_dir node_prefix npm_cli
    node_bin_dir="$(dirname "$node_bin")"
    node_prefix="$(dirname "$node_bin_dir")"
    npm_cli="$node_prefix/lib/node_modules/npm/bin/npm-cli.js"

    if [[ -f "$npm_cli" ]]; then
        PATH="$node_bin_dir:$PATH" NPM_CONFIG_UPDATE_NOTIFIER=false "$node_bin" "$npm_cli" "$@"
    elif [[ -x "$node_bin_dir/npm" ]]; then
        PATH="$node_bin_dir:$PATH" NPM_CONFIG_UPDATE_NOTIFIER=false "$node_bin_dir/npm" "$@"
    else
        PATH="$node_bin_dir:$PATH" NPM_CONFIG_UPDATE_NOTIFIER=false npm "$@"
    fi
}

# Auto-detect running directly from an extracted bundle directory
if [[ -z "$BUNDLE_DIR" && -x "$SCRIPT_DIR/pi-pocket-desktop" ]]; then
    BUNDLE_DIR="$SCRIPT_DIR"
fi

REPO_ROOT=""
if [[ -z "$BUNDLE_DIR" ]]; then
    if [[ -f "$SCRIPT_DIR/../Cargo.toml" ]]; then
        REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
    elif [[ -f "$SCRIPT_DIR/Cargo.toml" ]]; then
        REPO_ROOT="$SCRIPT_DIR"
    else
        echo "Error: cannot locate Cargo.toml or a bundle binary; pass --bundle-dir <dir>" >&2
        exit 1
    fi
else
    BUNDLE_DIR="$(cd "$BUNDLE_DIR" && pwd)"
fi

echo "==> Installing Pi Pocket Desktop"

# 1. Resolve or build --release desktop binary
if [[ -n "$BUNDLE_DIR" ]]; then
    BIN_SRC="$BUNDLE_DIR/pi-pocket-desktop"
    if [[ ! -f "$BIN_SRC" ]]; then
        echo "Error: bundle binary not found at $BIN_SRC" >&2
        exit 1
    fi
else
    BIN_SRC="$REPO_ROOT/target/release/pi-pocket-desktop"
    if [[ "$NO_BUILD" -eq 0 || ! -f "$BIN_SRC" ]]; then
        echo "--> Building pi-pocket-desktop (--release)…"
        cargo build --locked --release --manifest-path "$REPO_ROOT/Cargo.toml" -p pp-desktop --bin pi-pocket-desktop
    fi
fi

mkdir -p "$BIN_DIR"
install -Dm755 "$BIN_SRC" "$BIN_DIR/pi-pocket-desktop"
echo "    Installed binary: $BIN_DIR/pi-pocket-desktop"

# 2. Install or sync Node.js runtime
if [[ "$SKIP_NODE" -eq 0 ]]; then
    guard_managed_dir "Node.js" "$NODE_DIR" "$DEFAULT_NODE_DIR"
    mkdir -p "$(dirname "$NODE_DIR")"
    if [[ -n "$BUNDLE_DIR" && -d "$BUNDLE_DIR/node" ]]; then
        echo "--> Syncing bundled Node.js runtime into $NODE_DIR…"
        if [[ -L "$NODE_DIR" ]]; then
            rm -f "$NODE_DIR"
        fi
        if command -v rsync >/dev/null 2>&1; then
            mkdir -p "$NODE_DIR"
            rsync -a --delete "$BUNDLE_DIR/node/" "$NODE_DIR/"
        else
            rm -rf "$NODE_DIR"
            cp -a "$BUNDLE_DIR/node" "$NODE_DIR"
        fi
        mark_managed_dir "$NODE_DIR"
        echo "    Synced bundled Node.js: $NODE_DIR"
    elif [[ -z "$BUNDLE_DIR" ]]; then
        if node_version_ok "$NODE_DIR/bin/node"; then
            echo "    Using existing managed Node.js: $NODE_DIR/bin/node ($("$NODE_DIR/bin/node" --version))"
        elif command -v node >/dev/null 2>&1 && node_version_ok "$(command -v node)" && command -v npm >/dev/null 2>&1; then
            echo "    Using system Node.js: $(command -v node) ($(node --version))"
        else
            install_managed_node
        fi
    fi
fi

# 3. Install or sync Pi Pocket server runtime
if [[ "$SKIP_SERVER" -eq 0 ]]; then
    guard_managed_dir "server" "$SERVER_DIR" "$DEFAULT_SERVER_DIR"
    mkdir -p "$(dirname "$SERVER_DIR")"

    if [[ -n "$LOCAL_SERVER" ]]; then
        ABS_LOCAL_SERVER="$(cd "$LOCAL_SERVER" && pwd)"
        if [[ ! -f "$ABS_LOCAL_SERVER/bin/pi-pocket.js" \
            && ! -f "$ABS_LOCAL_SERVER/lib/node_modules/pi-pocket/bin/pi-pocket.js" \
            && ! -f "$ABS_LOCAL_SERVER/node_modules/pi-pocket/bin/pi-pocket.js" ]]; then
            echo "Error: --use-local-server path does not contain bin/pi-pocket.js: $ABS_LOCAL_SERVER" >&2
            exit 1
        fi
        rm -rf "$SERVER_DIR"
        ln -s "$ABS_LOCAL_SERVER" "$SERVER_DIR"
        echo "    Linked local server: $SERVER_DIR -> $ABS_LOCAL_SERVER"
        LOCAL_VERSION=""
        for candidate in "$ABS_LOCAL_SERVER" "$ABS_LOCAL_SERVER/lib/node_modules/pi-pocket" "$ABS_LOCAL_SERVER/node_modules/pi-pocket"; do
            LOCAL_VERSION="$(package_version "$candidate")"
            [[ -n "$LOCAL_VERSION" ]] && break
        done
        if [[ "$LOCAL_VERSION" != "$PI_POCKET_SERVER_VERSION" ]]; then
            echo "Warning: the local server is pi-pocket ${LOCAL_VERSION:-<unknown version>}; this app is tested with $PI_POCKET_SERVER_VERSION" >&2
        fi
    elif [[ -n "$BUNDLE_DIR" && -d "$BUNDLE_DIR/server" ]]; then
        echo "--> Syncing bundled Pi Pocket server into $SERVER_DIR…"
        if [[ -L "$SERVER_DIR" ]]; then
            rm -f "$SERVER_DIR"
        fi
        if command -v rsync >/dev/null 2>&1; then
            mkdir -p "$SERVER_DIR"
            rsync -a --delete "$BUNDLE_DIR/server/" "$SERVER_DIR/"
        else
            rm -rf "$SERVER_DIR"
            cp -a "$BUNDLE_DIR/server" "$SERVER_DIR"
        fi
        mark_managed_dir "$SERVER_DIR"
        echo "    Synced bundled server: $SERVER_DIR"
        BUNDLED_VERSION="$(package_version "$SERVER_DIR/lib/node_modules/pi-pocket")"
        if [[ "$BUNDLED_VERSION" != "$PI_POCKET_SERVER_VERSION" ]]; then
            echo "Warning: the bundled server is pi-pocket ${BUNDLED_VERSION:-<unknown version>}; this app is tested with $PI_POCKET_SERVER_VERSION" >&2
        fi
    else
        RESOLVED_NODE=""
        if node_version_ok "$NODE_DIR/bin/node"; then
            RESOLVED_NODE="$NODE_DIR/bin/node"
        elif command -v node >/dev/null 2>&1 && node_version_ok "$(command -v node)"; then
            RESOLVED_NODE="$(command -v node)"
        fi

        if [[ -z "$RESOLVED_NODE" ]]; then
            echo "Error: Node.js (>= 22.19) is required to install the Pi Pocket server (re-run without --skip-node to download Node.js v$NODE_VERSION automatically)" >&2
            exit 1
        fi

        if [[ -L "$SERVER_DIR" ]]; then
            rm -f "$SERVER_DIR"
        fi
        mkdir -p "$SERVER_DIR"
        echo "--> Installing $PI_POCKET_SERVER_SPEC into $SERVER_DIR (global prefix layout)…"
        if ! run_npm_for_node "$RESOLVED_NODE" install --global --prefix "$SERVER_DIR" --no-audit --no-fund --omit=dev --ignore-scripts "$PI_POCKET_SERVER_SPEC"; then
            echo "Error: failed to install $PI_POCKET_SERVER_SPEC from the npm registry; check the network and re-run install.sh" >&2
            exit 1
        fi
        mark_managed_dir "$SERVER_DIR"
        echo "    Installed managed server: $SERVER_DIR"
    fi
fi

# 4. Install vector icon
ICON_SRC=""
for candidate in \
    "${BUNDLE_DIR:+$BUNDLE_DIR/assets/pi-pocket-desktop.svg}" \
    "${BUNDLE_DIR:+$BUNDLE_DIR/pi-pocket-desktop.svg}" \
    "${REPO_ROOT:+$REPO_ROOT/assets/pi-pocket-desktop.svg}"; do
    if [[ -n "$candidate" && -f "$candidate" ]]; then
        ICON_SRC="$candidate"
        break
    fi
done

if [[ -n "$ICON_SRC" ]]; then
    install -Dm644 "$ICON_SRC" "$ICON_DIR/pi-pocket-desktop.svg"
    echo "    Installed icon: $ICON_DIR/pi-pocket-desktop.svg"
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -f -t "$DATA_HOME/icons/hicolor" >/dev/null 2>&1 || true
    fi
else
    echo "Warning: assets/pi-pocket-desktop.svg not found; skipping icon install" >&2
fi

# 5. Install the licence texts beside the managed runtime (~/.local/share/pi-pocket-desktop/)
LICENSE_DIR="$DATA_HOME/pi-pocket-desktop"
for name in LICENSE THIRD-PARTY-NOTICES; do
    for candidate in "${BUNDLE_DIR:+$BUNDLE_DIR/$name}" "${REPO_ROOT:+$REPO_ROOT/$name}"; do
        if [[ -n "$candidate" && -f "$candidate" ]]; then
            install -Dm644 "$candidate" "$LICENSE_DIR/$name"
            echo "    Installed $name: $LICENSE_DIR/$name"
            break
        fi
    done
done

# 6. Install XDG .desktop entry
mkdir -p "$APP_DIR"
DESKTOP_FILE="$APP_DIR/pi-pocket-desktop.desktop"
cat >"$DESKTOP_FILE" <<EOF
[Desktop Entry]
Name=Pi Pocket Desktop
Comment=Native Rust + Rune Desktop for Pi Pocket
Exec=$BIN_DIR/pi-pocket-desktop
Icon=pi-pocket-desktop
Type=Application
Categories=Development;Utility;
StartupWMClass=pi-pocket-desktop
Terminal=false
EOF
chmod 644 "$DESKTOP_FILE"
echo "    Installed desktop entry: $DESKTOP_FILE"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

echo "==> Pi Pocket Desktop installed successfully."
case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *)
        echo "Note: $BIN_DIR is not currently in your PATH. Add it to launch 'pi-pocket-desktop' from a terminal."
        ;;
esac
