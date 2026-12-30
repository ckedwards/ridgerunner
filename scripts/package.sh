#!/bin/sh
# Packs a release of Ridgerunner for one platform, as the release workflow
# does, into <out>/ridgerunner-<platform>.tar.gz:
#
#   scripts/package.sh <platform> <version> <ridge> <ridged folder> <ladybird install> <out>
#
# <ridge> is the app's release build for the platform, with the extension's
# helper (ridgerunner-extension-host) built beside it, <ridged folder> holds
# ridged-<platform> and waxwing-<platform> for every platform
# (scripts/ridged.sh on a Mac builds all three of each), and <ladybird
# install> is build.py's install for the platform.
#
# linux-x86_64, linux-aarch64: a prefix, as the app finds its parts from
# its own path (browser::bundled), so it runs from wherever it's unpacked:
#   ridgerunner/bin/ridge
#   ridgerunner/libexec/ridgerunner/ridged/ridged-<platform>, waxwing-<platform>
#   ridgerunner/libexec/ridgerunner/ladybird/
#   ridgerunner/libexec/ridgerunner/extension/: web/ and its helper
#   ridgerunner/share/applications/ridgerunner.desktop, share/icons/
#
# macos-aarch64: Ridgerunner.app, signed ad hoc, as nothing signs it yet:
#   Contents/MacOS/ridge
#   Contents/Resources/ridged/, Contents/Resources/ladybird/,
#   Contents/Resources/extension/
set -eu

[ $# -eq 6 ] || { sed -n '2,22p' "$0"; exit 2; }
platform=$1 version=$2 ridge=$3 ridged=$4 ladybird=$5
mkdir -p "$6"
out=$(cd "$6" && pwd)
root=$(cd "$(dirname "$0")/.." && pwd)
logos=$root/identity/logos

for p in linux-x86_64 linux-aarch64 macos-aarch64; do
    for program in ridged waxwing; do
        [ -f "$ridged/$program-$p" ] || { echo "package.sh: no $program-$p in $ridged" >&2; exit 1; }
    done
done
[ -f "$ladybird/.complete" ] || { echo "package.sh: $ladybird isn't a complete Ladybird install" >&2; exit 1; }
helper=$(dirname "$ridge")/ridgerunner-extension-host
[ -f "$helper" ] || { echo "package.sh: no $helper: build it with cargo build --release -p extension" >&2; exit 1; }

# The browser extension and its helper, which the cookie handoff puts in
# the app's data folder when it's turned on.
extension() {
    mkdir -p "$1"
    cp -R "$root/extensions/browser" "$1/web"
    install -m 755 "$helper" "$1/ridgerunner-extension-host"
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

case "$platform" in
linux-*)
    p=$work/ridgerunner
    mkdir -p "$p/bin" "$p/libexec/ridgerunner" "$p/share/applications"
    install -m 755 "$ridge" "$p/bin/ridge"
    cp -R "$ridged" "$p/libexec/ridgerunner/ridged"
    chmod 755 "$p"/libexec/ridgerunner/ridged/*
    cp -a "$ladybird" "$p/libexec/ridgerunner/ladybird"
    extension "$p/libexec/ridgerunner/extension"
    for size in 16 24 32 48 64 128 256 512; do
        mkdir -p "$p/share/icons/hicolor/${size}x$size/apps"
        cp "$logos/icon-$size.png" "$p/share/icons/hicolor/${size}x$size/apps/ridgerunner.png"
    done
    mkdir -p "$p/share/icons/hicolor/scalable/apps"
    cp "$logos/icon.svg" "$p/share/icons/hicolor/scalable/apps/ridgerunner.svg"
    # Exec is the command on the PATH; an installer may write its full path.
    # The window's app id is `ridgerunner`, which ties it to this entry.
    cat >"$p/share/applications/ridgerunner.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Ridgerunner
Comment=Run and supervise coding agents across your workspaces
Exec=ridge
Icon=ridgerunner
Terminal=false
Categories=Development;
StartupWMClass=ridgerunner
EOF
    echo "$version" >"$p/VERSION"
    tar -C "$work" -czf "$out/ridgerunner-$platform.tar.gz" ridgerunner
    ;;
macos-aarch64)
    app=$work/Ridgerunner.app
    c=$app/Contents
    mkdir -p "$c/MacOS" "$c/Resources"
    install -m 755 "$ridge" "$c/MacOS/ridge"
    cp -R "$ridged" "$c/Resources/ridged"
    chmod 755 "$c"/Resources/ridged/*
    # -R keeps the install's symlinks as symlinks
    cp -R "$ladybird" "$c/Resources/ladybird"
    extension "$c/Resources/extension"

    iconset=$work/Ridgerunner.iconset
    mkdir "$iconset"
    for size in 16 32 128 256 512; do
        cp "$logos/icon-$size.png" "$iconset/icon_${size}x$size.png"
    done
    cp "$logos/icon-32.png" "$iconset/icon_16x16@2x.png"
    cp "$logos/icon-64.png" "$iconset/icon_32x32@2x.png"
    cp "$logos/icon-256.png" "$iconset/icon_128x128@2x.png"
    cp "$logos/icon-512.png" "$iconset/icon_256x256@2x.png"
    cp "$logos/icon-1024.png" "$iconset/icon_512x512@2x.png"
    iconutil -c icns -o "$c/Resources/Ridgerunner.icns" "$iconset"

    cat >"$c/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Ridgerunner</string>
    <key>CFBundleDisplayName</key><string>Ridgerunner</string>
    <key>CFBundleIdentifier</key><string>io.github.ckedwards.ridgerunner</string>
    <key>CFBundleExecutable</key><string>ridge</string>
    <key>CFBundleIconFile</key><string>Ridgerunner</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>14.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

    # Every Mach-O inside first, Ladybird's in Resources among them, which
    # --deep doesn't reach, then the bundle, which seals the rest
    find "$c" -type f | while read -r f; do
        if file -b "$f" | grep -q '^Mach-O'; then
            codesign --force --sign - "$f"
        fi
    done
    codesign --force --deep --sign - "$app"
    codesign --verify --deep --strict --verbose=2 "$app"

    # no AppleDouble files for extended attributes
    COPYFILE_DISABLE=1 tar -C "$work" --no-mac-metadata -czf "$out/ridgerunner-$platform.tar.gz" Ridgerunner.app
    ;;
*)
    echo "package.sh: no package for $platform" >&2
    exit 2
    ;;
esac
echo "package.sh: $out/ridgerunner-$platform.tar.gz"
