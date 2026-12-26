#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# A private test bundle and image. No identity, signing service, network or installation.
set -euo pipefail
umask 077
fail() { printf '%s\n' "$*" >&2; exit 1; }
[[ $# == 2 && -n $1 && ! -e $1 && ! -L $1 ]] ||
    fail 'Usage / Kullanım  packaging/macos/build.sh NEW_DIRECTORY arm64|x86_64|universal'
[[ $(uname -s) == Darwin ]] || fail 'macOS required / macOS gerekli'
case $2 in
    x86_64) slices=(x86_64) ;;
    arm64|aarch64) slices=(arm64) ;;
    universal) slices=(arm64 x86_64) ;;
    *) fail 'Unknown architecture / Bilinmeyen mimari' ;;
esac
for tool in plutil iconutil sips lipo otool hdiutil; do
    command -v "$tool" >/dev/null || fail "Missing tool / Eksik araç  $tool"
done
mkdir -- "$1"
out=$(cd "$1" && pwd)
work=$(mktemp -d "$out/.stage.XXXXXXXX")
trap 'find "$work" -depth -delete' EXIT
cd "$(dirname "$0")/../.."
version=$(scripts/package-version.sh)
base=$(scripts/package-version.sh base)
revision=$(scripts/package-version.sh build)
name="Udfora-$version-$2-unsigned"
app="$work/volume/Udfora.app/Contents"
res="$app/Resources"
mkdir -p "$app/MacOS" "$res"
sed "s/@VERSION@/$version/g;s/@BASE@/$base/g;s/@REVISION@/$revision/g" packaging/macos/Info.plist.in >"$app/Info.plist"
plutil -lint "$app/Info.plist"

if [[ -z ${UDFORA_BIN_DIR:-} ]]; then
    export MACOSX_DEPLOYMENT_TARGET=11.0
    for slice in "${slices[@]}"; do
        target="${slice/arm64/aarch64}-apple-darwin"
        scripts/package-rust.sh build --locked --offline --release --no-default-features --target "$target" \
            -p udfora-cli -p udfora-desktop
    done
fi
for exe in udfora udfora-desktop; do
    dest="$app/MacOS/$exe"
    if [[ -n ${UDFORA_BIN_DIR:-} ]]; then
        cp "$UDFORA_BIN_DIR/$exe" "$dest"
    else
        parts=()
        for slice in "${slices[@]}"; do
            parts+=("${CARGO_TARGET_DIR:-target}/${slice/arm64/aarch64}-apple-darwin/release/$exe")
        done
        if [[ ${#parts[@]} == 1 ]]; then
            cp "${parts[0]}" "$dest"
        else
            lipo -create -output "$dest" "${parts[@]}"
        fi
    fi
    chmod 755 "$dest"
    scripts/package-rust.sh verify "$dest"
    scripts/package-version.sh check "$dest"
    # Some lipo versions interpret a second architecture as another input file.
    for slice in "${slices[@]}"; do lipo "$dest" -verify_arch "$slice"; done
    lipo -archs "$dest"
    # Fail on a build that still depends on a developer's private or Homebrew libraries.
    otool -arch all -L "$dest" | awk '
        /^[[:space:]]/ && $1 !~ /^\/(System\/Library\/|usr\/lib\/)/ {exit 1}
    ' || fail 'Review runtime libraries / Çalışma zamanı kitaplıklarını denetleyin'
done

if [[ -n ${UDFORA_NOTICES_DIR:-} ]]; then
    cp -R "$UDFORA_NOTICES_DIR" "$res/licenses"
else
    scripts/package-notices.sh "$res/licenses"
fi
[[ -z $(find "$res/licenses" -type l -print) ]] || fail 'Links in notices / Bildirimlerde bağlantı'
for file in LICENSE NOTICE THIRD-PARTY-NOTICES.md LICENSES/Apache-2.0.txt \
    LICENSES/third-party/ASSESSMENT.tsv docs/LICENSING.md dependencies/packages.tsv dependencies/files.tsv dependencies/REVIEW.tsv; do
    [[ -s "$res/licenses/$file" ]] || fail "Missing notice / Eksik bildirim  $file"
done
for file in LICENSE LICENSES/third-party/ASSESSMENT.tsv NOTICE THIRD-PARTY-NOTICES.md; do
    cmp "$file" "$res/licenses/$file"
done
icons="$work/Udfora.iconset"
mkdir "$icons"
for points in 16 32 128 256 512; do
    for scale in 1 2; do
        size=$((points * scale))
        suffix=''
        if [[ $scale == 2 ]]; then suffix='@2x'; fi
        sips -z "$size" "$size" packaging/assets/udfora.png \
            --out "$icons/icon_${points}x${points}$suffix.png" >/dev/null
    done
done
iconutil -c icns -o "$res/Udfora.icns" "$icons"
test -s "$res/Udfora.icns"
cp packaging/macos/README.md "$work/volume/"
find "$work/volume" -type d -exec chmod 755 {} +
find "$res" -type f -exec chmod 644 {} +
chmod 644 "$app/Info.plist" "$work/volume/README.md"
ln -s /Applications "$work/volume/Applications"
hdiutil create -quiet -volname Udfora -srcfolder "$work/volume" -format UDZO "$work/$name.dmg"
hdiutil verify "$work/$name.dmg"
mv "$work/volume/Udfora.app" "$work/$name.dmg" "$out/"
(cd "$out" && shasum -a 256 "$name.dmg" > SHA256SUMS)
printf '%s\n' 'Private test build without Developer ID or notarization / Developer ID ve noter onayı yok'
