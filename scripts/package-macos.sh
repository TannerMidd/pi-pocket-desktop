#!/usr/bin/env bash
# Turns a staged macOS release folder (the folder that the release workflow makes: the binary,
# node/, server/, LICENSE, THIRD-PARTY-NOTICES) into `Pi Pocket Desktop.app` inside a disk image.
#
# The app is ad-hoc signed, not notarized. Node.js keeps its own Developer ID signature.
# The run-time lookup in crates/pp-protocol/src/discovery.rs finds Node.js at
# Contents/Resources/node/bin/node and the server at
# Contents/Resources/server/lib/node_modules/pi-pocket/bin/pi-pocket.js (the macOS candidates
# `<exe_dir>/../Resources/...`), so the app needs no launcher and no environment variable.
#
# assets/macos/AppIcon-1024.png comes from assets/pi-pocket-desktop.svg (the runner has no SVG
# renderer). Make it again after a change to the SVG:
#   rsvg-convert -w 909 -h 909 assets/pi-pocket-desktop.svg -o /tmp/icon909.png
#   magick /tmp/icon909.png -background none -gravity center -extent 1024x1024 -strip \
#       assets/macos/AppIcon-1024.png
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

APP_NAME="Pi Pocket Desktop"
BUNDLE_ID="io.github.tannermidd.pi-pocket-desktop"
EXE_NAME="pi-pocket-desktop"
# Node.js v26 needs macOS 13.5 (its minos); the Rust binary needs 11.0 (arm64) or 10.12 (x64).
# check_min_os fails the job when a binary needs a newer macOS than this.
MIN_MACOS="13.5"

BUNDLE_DIR=""
ARCH=""
VERSION=""
OUT_DMG=""
ICON_PNG="$REPO_ROOT/assets/macos/AppIcon-1024.png"
APP_ONLY=""

usage() {
    cat <<'EOF'
Usage: package-macos.sh --bundle <dir> --arch <arm64|x64> --version <version> --out <file.dmg>

Makes "Pi Pocket Desktop.app" from a staged release folder and puts it, with a link to
/Applications, in a compressed disk image. Runs on macOS (hdiutil, codesign, sips, iconutil,
plutil, ditto). It checks the result and fails on a wrong result.

Options:
  --bundle <dir>       Staged folder: pi-pocket-desktop, node/, server/, LICENSE, THIRD-PARTY-NOTICES
  --arch <arch>        arm64 or x64 (the architecture of the binaries in the folder)
  --version <version>  App version, such as 0.1.0-alpha.1 (a leading "v" is removed)
  --out <file.dmg>     The disk image to write
  --icon <png>         A 1024x1024 PNG for the icon (default: assets/macos/AppIcon-1024.png)
  --app-only <dir>     Only stage the .app tree in <dir>: no icon, signature, disk image or
                       checks. For a test on a computer that is not a Mac.
  -h, --help           Show this help
EOF
}

die() {
    echo "Error: $*" >&2
    exit 1
}

need_value() {
    [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value"
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --bundle) need_value "$@"; BUNDLE_DIR="$2"; shift 2 ;;
        --arch) need_value "$@"; ARCH="$2"; shift 2 ;;
        --version) need_value "$@"; VERSION="${2#v}"; shift 2 ;;
        --out) need_value "$@"; OUT_DMG="$2"; shift 2 ;;
        --icon) need_value "$@"; ICON_PNG="$2"; shift 2 ;;
        --app-only) need_value "$@"; APP_ONLY="$2"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; die "unknown option '$1'" ;;
    esac
done

[[ -n "$BUNDLE_DIR" ]] || { usage >&2; die "--bundle is required"; }
[[ -n "$ARCH" ]] || { usage >&2; die "--arch is required"; }
[[ -n "$VERSION" ]] || { usage >&2; die "--version is required"; }
if [[ -z "$APP_ONLY" ]]; then
    [[ -n "$OUT_DMG" ]] || { usage >&2; die "--out is required"; }
    [[ "$OUT_DMG" == *.dmg ]] || die "--out must end in .dmg: $OUT_DMG"
fi

case "$ARCH" in
    arm64) MACHO_CPU="0c 00 00 01" ;;
    x64) MACHO_CPU="07 00 00 01" ;;
    *) die "unsupported --arch '$ARCH' (expected arm64 or x64)" ;;
esac

# SemVer with an optional pre-release part. CFBundleShortVersionString and CFBundleVersion take
# only the numbers (Apple: three integers separated by periods); the full version stays in the
# disk image name and in `pi-pocket-desktop --version`.
[[ "$VERSION" =~ ^([0-9]+\.[0-9]+\.[0-9]+)(-[0-9A-Za-z.-]+)?$ ]] \
    || die "--version '$VERSION' is not a version such as 0.1.0 or 0.1.0-alpha.1"
SHORT_VERSION="${BASH_REMATCH[1]}"

[[ -d "$BUNDLE_DIR" ]] || die "--bundle folder not found: $BUNDLE_DIR"
BUNDLE_DIR="$(cd "$BUNDLE_DIR" && pwd)"

SERVER_ENTRY_REL="server/lib/node_modules/pi-pocket/bin/pi-pocket.js"
for rel in "$EXE_NAME" node/bin/node node/LICENSE "$SERVER_ENTRY_REL" LICENSE THIRD-PARTY-NOTICES; do
    [[ -f "$BUNDLE_DIR/$rel" ]] || die "the staged folder has no $rel"
done
[[ -x "$BUNDLE_DIR/$EXE_NAME" ]] || die "$EXE_NAME in the staged folder is not executable"
[[ -x "$BUNDLE_DIR/node/bin/node" ]] || die "node/bin/node in the staged folder is not executable"

# Prints the first 4 bytes and the CPU type of a file as hex (a thin 64-bit Mach-O starts with
# "cf fa ed fe", then the CPU type in little-endian order).
macho_head() {
    od -An -tx1 -N8 "$1" | tr -s ' \n' ' ' | sed 's/^ //; s/ $//'
}

for rel in "$EXE_NAME" node/bin/node; do
    head_bytes="$(macho_head "$BUNDLE_DIR/$rel")"
    [[ "$head_bytes" == "cf fa ed fe $MACHO_CPU" ]] \
        || die "$rel is not a thin 64-bit Mach-O for $ARCH (first bytes: $head_bytes)"
done

# Every symbolic link must stay inside the app: codesign --strict rejects a link that points out.
while IFS= read -r -d '' link; do
    target="$(readlink "$link")"
    [[ "$target" != /* ]] || die "symbolic link with an absolute target: ${link#"$BUNDLE_DIR"/} -> $target"
    [[ -e "$link" ]] || die "broken symbolic link: ${link#"$BUNDLE_DIR"/} -> $target"
done < <(find "$BUNDLE_DIR" -type l -print0)

# Copies a folder tree. On macOS, ditto keeps modes and links and leaves out resource forks
# and extended attributes, which codesign does not accept in a bundle.
copy_tree() {
    if command -v ditto >/dev/null 2>&1; then
        ditto --norsrc --noextattr --noacl "$1" "$2"
    else
        mkdir -p "$2"
        cp -a "$1/." "$2/"
    fi
}

# The XML of Contents/Info.plist. All values are fixed or validated above.
write_info_plist() {
    cat >"$1" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>$APP_NAME</string>
	<key>CFBundleExecutable</key>
	<string>$EXE_NAME</string>
	<key>CFBundleIconFile</key>
	<string>AppIcon</string>
	<key>CFBundleIdentifier</key>
	<string>$BUNDLE_ID</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>$APP_NAME</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$SHORT_VERSION</string>
	<key>CFBundleVersion</key>
	<string>$SHORT_VERSION</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.developer-tools</string>
	<key>LSMinimumSystemVersion</key>
	<string>$MIN_MACOS</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSHumanReadableCopyright</key>
	<string>Copyright (c) 2026 Tanner Middleton. MIT License.</string>
	<key>NSLocalNetworkUsageDescription</key>
	<string>Pi Pocket Desktop connects to Pi Pocket servers on your local network when you give it such an address.</string>
	<key>NSMicrophoneUsageDescription</key>
	<string>Pi Pocket Desktop uses the microphone for dictation.</string>
</dict>
</plist>
EOF
}

# Builds "<dir>/Pi Pocket Desktop.app" from the staged folder (no icon, no signature).
stage_app() {
    local app="$1/$APP_NAME.app"
    local res="$app/Contents/Resources"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$res"
    install -m 755 "$BUNDLE_DIR/$EXE_NAME" "$app/Contents/MacOS/$EXE_NAME"
    copy_tree "$BUNDLE_DIR/node" "$res/node"
    copy_tree "$BUNDLE_DIR/server" "$res/server"
    install -m 644 "$BUNDLE_DIR/LICENSE" "$res/LICENSE"
    install -m 644 "$BUNDLE_DIR/THIRD-PARTY-NOTICES" "$res/THIRD-PARTY-NOTICES"
    write_info_plist "$app/Contents/Info.plist"
    grep -q '<key>NSMicrophoneUsageDescription</key>' "$app/Contents/Info.plist" \
        || die "NSMicrophoneUsageDescription is missing from Info.plist"
    printf 'APPL????' >"$app/Contents/PkgInfo"
}

if [[ -n "$APP_ONLY" ]]; then
    mkdir -p "$APP_ONLY"
    stage_app "$APP_ONLY"
    echo "==> Staged (no icon, no signature, no disk image): $APP_ONLY/$APP_NAME.app"
    exit 0
fi

[[ "$(uname -s)" == "Darwin" ]] || die "this script makes the disk image only on macOS (use --app-only on other systems)"
for tool in hdiutil codesign sips iconutil plutil ditto otool xattr shasum perl; do
    command -v "$tool" >/dev/null 2>&1 || die "$tool is not installed"
done
[[ -f "$ICON_PNG" ]] || die "icon not found: $ICON_PNG"

WORK="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/pp-package-macos.XXXXXX")"
MOUNT_POINT=""
cleanup() {
    if [[ -n "$MOUNT_POINT" ]]; then
        hdiutil detach "$MOUNT_POINT" -force >/dev/null 2>&1 || true
    fi
    rm -rf "$WORK"
}
trap cleanup EXIT

DMG_SRC="$WORK/dmg"
mkdir -p "$DMG_SRC"
APP="$DMG_SRC/$APP_NAME.app"
RES="$APP/Contents/Resources"

echo "==> Staging $APP_NAME.app ($ARCH, $VERSION)"
stage_app "$DMG_SRC"

echo "==> Making the icon from $ICON_PNG"
ICONSET="$WORK/AppIcon.iconset"
mkdir -p "$ICONSET"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$ICON_PNG" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$ICON_PNG" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$RES/AppIcon.icns"
[[ -s "$RES/AppIcon.icns" ]] || die "iconutil made no AppIcon.icns"

echo "==> Checking Info.plist"
plutil -lint "$APP/Contents/Info.plist"
[[ "$(plutil -extract CFBundleExecutable raw "$APP/Contents/Info.plist")" == "$EXE_NAME" ]] \
    || die "CFBundleExecutable in Info.plist is wrong"
[[ -n "$(plutil -extract NSMicrophoneUsageDescription raw "$APP/Contents/Info.plist")" ]] \
    || die "NSMicrophoneUsageDescription in Info.plist is missing or empty"

# Prints the lowest macOS version that a Mach-O file needs (LC_BUILD_VERSION minos, or
# LC_VERSION_MIN_MACOSX version).
min_os_of() {
    otool -l "$1" | awk '
        /cmd LC_BUILD_VERSION/ { want = "minos" }
        /cmd LC_VERSION_MIN_MACOSX/ { want = "version" }
        want != "" && $1 == want { print $2; exit }
    '
}

# True when version $1 is not newer than version $2 (both are numbers separated by periods).
version_le() {
    awk -v a="$1" -v b="$2" 'BEGIN {
        na = split(a, x, "."); nb = split(b, y, ".")
        for (i = 1; i <= 3; i++) {
            p = (i <= na) ? x[i] + 0 : 0; q = (i <= nb) ? y[i] + 0 : 0
            if (p < q) exit 0
            if (p > q) exit 1
        }
        exit 0
    }'
}

echo "==> Checking the lowest macOS version ($MIN_MACOS)"
for bin in "$APP/Contents/MacOS/$EXE_NAME" "$RES/node/bin/node"; do
    need="$(min_os_of "$bin")"
    [[ -n "$need" ]] || die "no minimum macOS version found in $bin"
    echo "    ${bin#"$APP"/}: macOS $need"
    version_le "$need" "$MIN_MACOS" || die "${bin#"$APP"/} needs macOS $need, but LSMinimumSystemVersion is $MIN_MACOS"
done

echo "==> Signing (ad-hoc)"
xattr -cr "$APP"
# Node.js from nodejs.org has a Developer ID signature (Node.js Foundation) with the hardened
# runtime and its entitlements (JIT, disable-library-validation for native addons). It stays.
codesign --verify --strict "$RES/node/bin/node" \
    || die "node/bin/node has no valid signature of its own"
# Other Mach-O files in Resources (native addons of npm packages): give an ad-hoc signature to
# each one that has no valid signature (an arm64 file without a signature does not load).
while IFS= read -r -d '' file; do
    [[ "$file" == "$RES/node/bin/node" ]] && continue
    case "$(od -An -tx1 -N4 "$file" | tr -d ' \n')" in
        cffaedfe|cafebabe) ;;
        *) continue ;;
    esac
    if ! codesign --verify --strict "$file" >/dev/null 2>&1; then
        echo "    ad-hoc signing ${file#"$APP"/}"
        codesign --force --sign - --timestamp=none "$file"
    fi
done < <(find "$RES" -type f -size +1k -print0)
# The bundle last: this signs Contents/MacOS/pi-pocket-desktop, binds Info.plist, and seals
# every file in Resources. No --deep: it must not sign Node.js again.
codesign --force --sign - --timestamp=none --identifier "$BUNDLE_ID" "$APP"

echo "==> Checking the signature"
codesign --verify --deep --strict --verbose=2 "$APP"
codesign --display --verbose=4 "$APP" 2>&1 | sed 's/^/    /'
node_sig="$(codesign --display --verbose=2 "$RES/node/bin/node" 2>&1)"
grep -q '^Authority=Developer ID Application: Node.js Foundation' <<<"$node_sig" \
    || die "node/bin/node lost its Node.js Foundation signature"
echo "    Gatekeeper assessment (expected: rejected, because the app is not notarized):"
spctl --assess --type execute -vv "$APP" 2>&1 | sed 's/^/    /' || true

# Runs a command with a time limit (macOS has no `timeout`).
run_limited() {
    local seconds="$1"
    shift
    perl -e 'alarm shift; exec @ARGV or die "exec: $!\n"' "$seconds" "$@"
}

# Starts the app binary and Node.js inside a bundle (only on a runner of the same architecture).
smoke_test() {
    local app="$1" host_arch got
    host_arch="$(uname -m)"
    if [[ ("$ARCH" == arm64 && "$host_arch" != arm64) || ("$ARCH" == x64 && "$host_arch" != x86_64) ]]; then
        echo "    Skipped: the runner is $host_arch, the app is $ARCH"
        return 0
    fi
    got="$(run_limited 30 "$app/Contents/MacOS/$EXE_NAME" --version)" \
        || die "$EXE_NAME --version failed in ${app}"
    echo "    $got"
    [[ "$got" == "$EXE_NAME $VERSION" ]] || die "$EXE_NAME --version printed '$got', expected '$EXE_NAME $VERSION'"
    got="$(run_limited 30 "$app/Contents/Resources/node/bin/node" --version)" || die "bundled node does not start"
    echo "    node $got"
    if [[ -n "${NODE_VERSION:-}" && "$got" != "v$NODE_VERSION" ]]; then
        die "bundled node is $got, expected v$NODE_VERSION"
    fi
    got="$(run_limited 30 "$app/Contents/Resources/node/bin/node" -p \
        "require(process.argv[1]).version" "$app/Contents/Resources/server/lib/node_modules/pi-pocket/package.json")" \
        || die "bundled node cannot read the server package"
    echo "    pi-pocket server $got"
}

echo "==> Starting the app binary in the bundle"
smoke_test "$APP"

echo "==> Making the disk image"
ln -s /Applications "$DMG_SRC/Applications"
# hdiutil can guess a too small size for a tree with many small files: give a size with room.
size_mb="$(du -sm "$DMG_SRC" | awk '{print int($1 * 1.25) + 64}')"
mkdir -p "$(dirname "$OUT_DMG")"
rm -f "$OUT_DMG"
hdiutil create -volname "$APP_NAME" -srcfolder "$DMG_SRC" -fs HFS+ -size "${size_mb}m" \
    -format UDZO -imagekey zlib-level=9 "$OUT_DMG"

echo "==> Checking the disk image"
hdiutil verify "$OUT_DMG"
MOUNT_POINT="$WORK/mnt"
mkdir -p "$MOUNT_POINT"
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$MOUNT_POINT" "$OUT_DMG" >/dev/null
find "$MOUNT_POINT" -maxdepth 1 -exec ls -ld {} + | sed 's/^/    /'
[[ "$(readlink "$MOUNT_POINT/Applications")" == "/Applications" ]] || die "the disk image has no link to /Applications"
[[ -d "$MOUNT_POINT/$APP_NAME.app" ]] || die "the disk image has no $APP_NAME.app"
codesign --verify --deep --strict "$MOUNT_POINT/$APP_NAME.app" || die "the app in the disk image fails codesign --verify"
for rel in Contents/Resources/LICENSE Contents/Resources/THIRD-PARTY-NOTICES Contents/Resources/node/LICENSE \
    "Contents/Resources/$SERVER_ENTRY_REL" Contents/Resources/AppIcon.icns; do
    [[ -f "$MOUNT_POINT/$APP_NAME.app/$rel" ]] || die "the app in the disk image has no $rel"
done
smoke_test "$MOUNT_POINT/$APP_NAME.app"

# The in-app update (crates/pp-desktop/src/updater/apply_macos.rs) on the real app: ditto from the
# image into a hidden folder beside an installed copy, check the copy, then 2 renames.
echo "==> Checking the in-app update swap"
SWAP="$WORK/swap"
mkdir -p "$SWAP/.$APP_NAME.app.update"
ditto "$MOUNT_POINT/$APP_NAME.app" "$SWAP/$APP_NAME.app"
ditto "$MOUNT_POINT/$APP_NAME.app" "$SWAP/.$APP_NAME.app.update/$APP_NAME.app"
codesign --verify --deep --strict "$SWAP/.$APP_NAME.app.update/$APP_NAME.app" || die "the update copy fails codesign --verify"
mv "$SWAP/$APP_NAME.app" "$SWAP/.$APP_NAME.app.old"
mv "$SWAP/.$APP_NAME.app.update/$APP_NAME.app" "$SWAP/$APP_NAME.app"
codesign --verify --deep --strict "$SWAP/$APP_NAME.app" || die "the swapped app fails codesign --verify"
[[ -d "$SWAP/.$APP_NAME.app.old/Contents" ]] || die "the swap lost the old app"
smoke_test "$SWAP/$APP_NAME.app"
rm -rf "$SWAP"

hdiutil detach "$MOUNT_POINT" >/dev/null
MOUNT_POINT=""

ls -lh "$OUT_DMG"
shasum -a 256 "$OUT_DMG"
echo "==> Disk image ready: $OUT_DMG"
