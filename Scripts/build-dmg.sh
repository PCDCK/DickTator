#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export COPYFILE_DISABLE=1
packager="${DMGBUILD:-.build/dmg-env/bin/dmgbuild}"
if [[ ! -x "$packager" ]]; then
    echo "Install dmgbuild first. See CONTRIBUTING.md." >&2
    exit 1
fi
# Avoid embedding paths from the build machine in Rust diagnostics.
CARGO_PROFILE_RELEASE_TRIM_PATHS=object ./Build.command --release
out="$PWD/.build/release-package"
app="$out/DickTator.app"
binary="$app/Contents/MacOS/DickTator"
if LC_ALL=C grep -aFq -e "$PWD/" -e "$(pwd -P)/" -e "$HOME/" "$binary"; then
    echo "Local build path found in the application. Stopping before packaging." >&2
    exit 1
fi
stage="$(mktemp -d "$PWD/.build/dmg.XXXXXX")"
swift Scripts/InstallerBackground.swift "$stage"
"$packager" -s Scripts/dmg-settings.py -D "app=$app" -D "background=$stage/Install.png" \
    DickTator "$stage/DickTator.dmg"
hdiutil verify "$stage/DickTator.dmg" -quiet
mount="$stage/mount"
mkdir "$mount"
hdiutil attach -nobrowse -readonly -mountpoint "$mount" -quiet "$stage/DickTator.dmg"
trap 'hdiutil detach -quiet "$mount"' EXIT
[[ "$(readlink "$mount/Applications")" == /Applications ]]
codesign --verify --strict --deep "$mount/DickTator.app"
diff -qr "$app" "$mount/DickTator.app"
hdiutil detach -quiet "$mount"
trap - EXIT
rmdir "$mount"
mv "$stage/DickTator.dmg" "$out/"
rm "$stage/Install.png" "$stage/Install@2x.png"
rmdir "$stage"
cd "$out"
shasum -a 256 DickTator.dmg > DickTator.dmg.sha256
shasum -a 256 -c DickTator.dmg.sha256
echo "$out/DickTator.dmg"
