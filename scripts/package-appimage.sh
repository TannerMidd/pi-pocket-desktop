#!/usr/bin/env bash
# Turns a staged Linux release bundle (scripts/bundle.sh) into one AppImage file.
# The AppImage holds the binary, the pinned Node.js and the Pi Pocket server, at the paths
# that crates/pp-protocol/src/discovery.rs finds next to the binary:
#   usr/bin/pi-pocket-desktop
#   usr/share/pi-pocket-desktop/node/bin/node
#   usr/share/pi-pocket-desktop/server/lib/node_modules/pi-pocket/bin/pi-pocket.js
# The only bundled shared library is libatomic.so.1 for Node.js. The binary needs only glibc,
# libm and libgcc_s, and it loads the display and GPU libraries (Wayland, xcb, xkbcommon,
# Vulkan, fontconfig) from the host.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

APPIMAGETOOL_VERSION="1.9.1"
APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/$APPIMAGETOOL_VERSION/appimagetool-x86_64.AppImage"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
# appimagetool downloads the newest runtime when no --runtime-file is given: pin it.
RUNTIME_VERSION="20251108"
RUNTIME_URL="https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_VERSION/runtime-x86_64"
RUNTIME_SHA256="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"

APP_ID="pi-pocket-desktop"
BUNDLE=""
OUT=""
VERSION=""

usage() {
    cat <<'EOF'
Usage: package-appimage.sh --bundle <dir|tar.gz> --out <file.AppImage> [--version <v>]

Packs a staged Linux x86_64 release bundle (the folder or the tar.gz from scripts/bundle.sh)
into one AppImage. It downloads appimagetool and the AppImage runtime (pinned, SHA-256 checked)
into $XDG_CACHE_HOME/pi-pocket-desktop/downloads. No FUSE is needed to build.

Options:
  --bundle <path>   Staged bundle folder, or its .tar.gz
  --out <path>      Output file (for example dist/pi-pocket-desktop-x86_64.AppImage)
  --version <v>     Version for the desktop entry (default: the workspace version in Cargo.toml)
  -h, --help        Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --bundle)
            [[ $# -ge 2 ]] || { echo "Error: --bundle requires a path" >&2; exit 1; }
            BUNDLE="$2"
            shift 2
            ;;
        --out)
            [[ $# -ge 2 ]] || { echo "Error: --out requires a path" >&2; exit 1; }
            OUT="$2"
            shift 2
            ;;
        --version)
            [[ $# -ge 2 ]] || { echo "Error: --version requires a value" >&2; exit 1; }
            VERSION="$2"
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

[[ -n "$BUNDLE" && -n "$OUT" ]] || { usage >&2; exit 1; }
[[ -e "$BUNDLE" ]] || { echo "Error: bundle not found: $BUNDLE" >&2; exit 1; }
if [[ "$(uname -m)" != "x86_64" ]]; then
    echo "Error: this script builds the x86_64 AppImage on an x86_64 host only" >&2
    exit 1
fi

if [[ -z "$VERSION" ]]; then
    VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$REPO_ROOT/Cargo.toml" | head -n 1)"
fi
[[ -n "$VERSION" ]] || { echo "Error: no version (pass --version)" >&2; exit 1; }

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/pi-pocket-appimage.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

# Downloads <url> into the cache once and checks its SHA-256 each time; prints the path.
fetch_pinned() {
    local url="$1" sha="$2" name="$3"
    local cache_dir="${XDG_CACHE_HOME:-$HOME/.cache}/pi-pocket-desktop/downloads"
    local file="$cache_dir/$name"
    mkdir -p "$cache_dir"
    if [[ -f "$file" ]] && echo "$sha  $file" | sha256sum -c --status -; then
        printf '%s\n' "$file"
        return 0
    fi
    echo "==> Downloading $url" >&2
    curl --fail --silent --show-error --location --retry 5 --retry-all-errors --retry-delay 10 --proto '=https' --tlsv1.2 \
        -o "$file.part.$$" "$url"
    if ! echo "$sha  $file.part.$$" | sha256sum -c --status -; then
        rm -f "$file.part.$$"
        echo "Error: SHA-256 mismatch for $url (expected $sha)" >&2
        exit 1
    fi
    mv -f "$file.part.$$" "$file"
    chmod 755 "$file"
    printf '%s\n' "$file"
}

if [[ -f "$BUNDLE" ]]; then
    echo "==> Extracting $BUNDLE"
    mkdir -p "$TMP_DIR/bundle"
    tar -xzf "$BUNDLE" -C "$TMP_DIR/bundle"
    SRC="$(find "$TMP_DIR/bundle" -mindepth 1 -maxdepth 2 -type f -name "$APP_ID" -printf '%h\n' | head -n 1)"
else
    SRC="$(cd "$BUNDLE" && pwd)"
fi
for need in "$APP_ID" node/bin/node node/LICENSE server/lib/node_modules/pi-pocket/bin/pi-pocket.js \
    assets/pi-pocket-desktop.svg LICENSE THIRD-PARTY-NOTICES; do
    if [[ -z "$SRC" || ! -e "$SRC/$need" ]]; then
        echo "Error: the bundle has no $need" >&2
        exit 1
    fi
done

APPDIR="$TMP_DIR/AppDir"
SHARE="$APPDIR/usr/share"
echo "==> Building the AppDir"
install -Dm755 "$SRC/$APP_ID" "$APPDIR/usr/bin/$APP_ID"
mkdir -p "$SHARE/$APP_ID"
cp -a "$SRC/node" "$SRC/server" "$SHARE/$APP_ID/"
install -Dm644 "$SRC/LICENSE" "$SHARE/doc/$APP_ID/LICENSE"
install -Dm644 "$SRC/THIRD-PARTY-NOTICES" "$SHARE/doc/$APP_ID/THIRD-PARTY-NOTICES"
install -Dm644 "$SRC/node/LICENSE" "$SHARE/doc/$APP_ID/LICENSE.node"

# The official Node.js binary needs libatomic.so.1, which minimal and some desktop systems do not
# have. Ship the build host's copy in node/lib and point only node at it (RUNPATH, so the server's
# child processes do not inherit a library path).
for tool in patchelf file; do
    command -v "$tool" >/dev/null 2>&1 || { echo "Error: $tool is required" >&2; exit 1; }
done
LIBATOMIC="$(ldconfig -p | awk '/libatomic\.so\.1 \(libc6,x86-64\)/ { print $NF; exit }')"
[[ -n "$LIBATOMIC" ]] || { echo "Error: libatomic.so.1 is not on the build host (install libatomic1)" >&2; exit 1; }
install -Dm644 "$(readlink -f "$LIBATOMIC")" "$SHARE/$APP_ID/node/lib/libatomic.so.1"
# shellcheck disable=SC2016 # $ORIGIN is for the dynamic loader, not the shell.
patchelf --set-rpath '$ORIGIN/../lib' "$SHARE/$APP_ID/node/bin/node"
if [[ -f /usr/share/doc/libatomic1/copyright ]]; then
    install -Dm644 /usr/share/doc/libatomic1/copyright "$SHARE/doc/$APP_ID/LICENSE.libatomic"
else
    echo "libatomic.so.1 is part of GCC: GPL-3.0-or-later WITH GCC-exception-3.1 (https://gcc.gnu.org/onlinedocs/libstdc++/manual/license.html)" \
        >"$SHARE/doc/$APP_ID/LICENSE.libatomic"
fi

SVG="$SRC/assets/pi-pocket-desktop.svg"
install -Dm644 "$SVG" "$SHARE/icons/hicolor/scalable/apps/$APP_ID.svg"
install -Dm644 "$SVG" "$APPDIR/$APP_ID.svg"
PNG="$SHARE/icons/hicolor/256x256/apps/$APP_ID.png"
mkdir -p "$(dirname "$PNG")"
if command -v rsvg-convert >/dev/null 2>&1; then
    rsvg-convert -w 256 -h 256 -o "$PNG" "$SVG"
elif command -v magick >/dev/null 2>&1; then
    magick -background none -density 192 "$SVG" -resize 256x256 "$PNG"
else
    rm -rf "$SHARE/icons/hicolor/256x256"
    PNG=""
    echo "Warning: no rsvg-convert or magick: the AppImage has the SVG icon only" >&2
fi
if [[ -n "$PNG" ]]; then
    ln -s "usr/share/icons/hicolor/256x256/apps/$APP_ID.png" "$APPDIR/.DirIcon"
else
    ln -s "$APP_ID.svg" "$APPDIR/.DirIcon"
fi

cat >"$APPDIR/$APP_ID.desktop" <<EOF
[Desktop Entry]
Name=Pi Pocket Desktop
Comment=Native desktop app for Pi Pocket
Exec=$APP_ID %U
Icon=$APP_ID
Type=Application
Categories=Development;Utility;
StartupWMClass=$APP_ID
Terminal=false
X-AppImage-Version=$VERSION
EOF
install -Dm644 "$APPDIR/$APP_ID.desktop" "$SHARE/applications/$APP_ID.desktop"

# The app finds node/ and server/ from its own path (/proc/self/exe), so AppRun only starts it.
cat >"$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/pi-pocket-desktop" "$@"
EOF
chmod 755 "$APPDIR/AppRun"

APPIMAGETOOL="$(fetch_pinned "$APPIMAGETOOL_URL" "$APPIMAGETOOL_SHA256" "appimagetool-$APPIMAGETOOL_VERSION-x86_64.AppImage")"
RUNTIME="$(fetch_pinned "$RUNTIME_URL" "$RUNTIME_SHA256" "appimage-runtime-$RUNTIME_VERSION-x86_64")"

mkdir -p "$(dirname "$OUT")"
rm -f "$OUT"
echo "==> Packing $OUT (appimagetool $APPIMAGETOOL_VERSION, runtime $RUNTIME_VERSION)"
# APPIMAGE_EXTRACT_AND_RUN: build hosts (CI runners, containers) often have no FUSE.
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 VERSION="$VERSION" \
    "$APPIMAGETOOL" --no-appstream --runtime-file "$RUNTIME" "$APPDIR" "$OUT"
chmod 755 "$OUT"
ls -lh "$OUT"
echo "==> AppImage ready: $OUT"
