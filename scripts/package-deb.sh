#!/usr/bin/env bash
# Turns a staged Linux release bundle (scripts/bundle.sh) into a Debian package (dpkg-deb).
# Layout: /opt/pi-pocket-desktop/{pi-pocket-desktop,node,server} (the binary finds node/ and
# server/ beside its real path), a /usr/bin link, the desktop entry, the icons and the licences.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

APP_ID="pi-pocket-desktop"
BUNDLE=""
OUT=""
VERSION=""

usage() {
    cat <<'EOF'
Usage: package-deb.sh --bundle <dir|tar.gz> --out <file.deb> [--version <v>]

Packs a staged Linux x86_64 release bundle (the folder or the tar.gz from scripts/bundle.sh)
into an amd64 .deb with dpkg-deb. A version with a hyphen (0.1.0-alpha.1) becomes 0.1.0~alpha.1,
so that the final 0.1.0 sorts after it.

Options:
  --bundle <path>   Staged bundle folder, or its .tar.gz
  --out <path>      Output file (for example dist/pi-pocket-desktop_0.1.0~alpha.1_amd64.deb)
  --version <v>     Version (default: the workspace version in Cargo.toml)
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
command -v dpkg-deb >/dev/null 2>&1 || { echo "Error: dpkg-deb is required" >&2; exit 1; }

if [[ -z "$VERSION" ]]; then
    VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$REPO_ROOT/Cargo.toml" | head -n 1)"
fi
[[ -n "$VERSION" ]] || { echo "Error: no version (pass --version)" >&2; exit 1; }
DEB_VERSION="${VERSION/-/\~}"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/pi-pocket-deb.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

if [[ -f "$BUNDLE" ]]; then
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

ROOT="$TMP_DIR/root"
OPT="$ROOT/opt/$APP_ID"
DOC="$ROOT/usr/share/doc/$APP_ID"
install -Dm755 "$SRC/$APP_ID" "$OPT/$APP_ID"
cp -a "$SRC/node" "$SRC/server" "$OPT/"
mkdir -p "$ROOT/usr/bin"
ln -s "/opt/$APP_ID/$APP_ID" "$ROOT/usr/bin/$APP_ID"
install -Dm644 "$SRC/LICENSE" "$DOC/copyright"
install -Dm644 "$SRC/THIRD-PARTY-NOTICES" "$DOC/THIRD-PARTY-NOTICES"
install -Dm644 "$SRC/node/LICENSE" "$DOC/LICENSE.node"

SVG="$SRC/assets/pi-pocket-desktop.svg"
install -Dm644 "$SVG" "$ROOT/usr/share/icons/hicolor/scalable/apps/$APP_ID.svg"
if command -v rsvg-convert >/dev/null 2>&1; then
    mkdir -p "$ROOT/usr/share/icons/hicolor/256x256/apps"
    rsvg-convert -w 256 -h 256 -o "$ROOT/usr/share/icons/hicolor/256x256/apps/$APP_ID.png" "$SVG"
fi

mkdir -p "$ROOT/usr/share/applications"
cat >"$ROOT/usr/share/applications/$APP_ID.desktop" <<EOF
[Desktop Entry]
Name=Pi Pocket Desktop
Comment=Native desktop app for Pi Pocket
Exec=/usr/bin/$APP_ID %U
Icon=$APP_ID
Type=Application
Categories=Development;Utility;
StartupWMClass=$APP_ID
Terminal=false
EOF

# Depends: the libraries the binary and Node link (NEEDED), with the newest glibc symbol version
# they use. Recommends: what the binary loads at run time (dlopen) for its window and GPU.
glibc_min="$(objdump -T "$OPT/$APP_ID" "$OPT/node/bin/node" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -n 1)"
[[ -n "$glibc_min" ]] || { echo "Error: cannot read the glibc version (objdump)" >&2; exit 1; }
size_kib="$(du -sk "$ROOT" | cut -f1)"

mkdir -p "$ROOT/DEBIAN"
cat >"$ROOT/DEBIAN/control" <<EOF
Package: $APP_ID
Version: $DEB_VERSION
Architecture: amd64
Maintainer: Tanner Middleton <https://github.com/TannerMidd/pi-pocket-desktop>
Installed-Size: $size_kib
Depends: libc6 (>= $glibc_min), libgcc-s1, libstdc++6, libatomic1, libwayland-client0, libxkbcommon0, libvulkan1, libfontconfig1
Recommends: mesa-vulkan-drivers | vulkan-icd, libxcb1, libxkbcommon-x11-0
Section: devel
Priority: optional
Homepage: https://github.com/TannerMidd/pi-pocket-desktop
Description: Native desktop app for Pi Pocket
 Pi Pocket Desktop is a native app for Pi Pocket. It includes Node.js and a
 tested Pi Pocket server release in /opt/pi-pocket-desktop.
EOF

mkdir -p "$(dirname "$OUT")"
dpkg-deb --root-owner-group --build "$ROOT" "$OUT"
ls -lh "$OUT"
echo "==> Debian package ready: $OUT"
