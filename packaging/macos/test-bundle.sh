#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Run only on a matching macOS host. Writes test Services into a new temporary HOME.
set -euo pipefail
umask 077
if [[ $# != 1 || $(uname -s) != Darwin || ! -d "$1/Udfora.app" ]]; then
    echo 'Usage on macOS / macOS üzerinde  packaging/macos/test-bundle.sh BUILD_DIRECTORY' >&2
    exit 2
fi
root=$(cd "$1" && pwd -P)
cd "$(dirname "$0")/../.."
images=("$root"/Udfora-*-unsigned.dmg)
[[ ${#images[@]} == 1 && -f ${images[0]} ]]
(cd "$root" && shasum -a 256 -c SHA256SUMS)
hdiutil verify "${images[0]}"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/udfora-native.XXXXXXXX")
scratch=$(cd "$scratch" && pwd -P)
volume="$scratch/volume"
mounted=no
cleanup() {
    if [[ $mounted == yes ]]; then hdiutil detach "$volume" || return 1; fi
    find "$scratch" -depth -delete
}
trap cleanup EXIT
export HOME=$scratch/home CFFIXED_USER_HOME=$scratch/home
services=$HOME/Library/Services
mkdir "$HOME" "$volume"

# Install from the verified disk image in a disposable folder. No Finder session changes.
hdiutil attach -quiet -readonly -nobrowse -noautoopen -mountpoint "$volume" "${images[0]}"
mounted=yes
test "$(readlink "$volume/Applications")" = /Applications
test -s "$volume/README.md"
install_dir="$scratch/İş & ücret '100%'"
mkdir "$install_dir"
ditto "$volume/Udfora.app" "$install_dir/Udfora.app"
hdiutil detach "$volume"
mounted=no
app="$install_dir/Udfora.app/Contents"
cli="$app/MacOS/udfora"
diff -qr "$app" "$root/Udfora.app/Contents"
plutil -lint "$app/Info.plist"
version=$(scripts/package-version.sh)
[[ "$(plutil -extract UdforaVersion raw "$app/Info.plist")" == "$version" ]]
[[ "$(plutil -extract CFBundleShortVersionString raw "$app/Info.plist")" == "$(scripts/package-version.sh base)" ]]
[[ "$(plutil -extract CFBundleVersion raw "$app/Info.plist")" == "$(scripts/package-version.sh build)" ]]
[[ "$("$cli" --version)" == "udfora $version" ]]
test -s "$app/Resources/Udfora.icns"
test -s "$app/Resources/licenses/NOTICE"
for exe in "$cli" "$app/MacOS/udfora-desktop"; do
    test -x "$exe"
    lipo "$exe" -verify_arch "$(uname -m)"
    if [[ ${images[0]} == *-universal-unsigned.dmg ]]; then
        lipo "$exe" -verify_arch arm64
        lipo "$exe" -verify_arch x86_64
    fi
done
"$cli" --lang tr menu install
test -d "$services/UDF'ye dönüştür.workflow"
"$cli" --lang en menu install
test ! -d "$services/UDF'ye dönüştür.workflow"
for label in 'Convert to UDF' 'Convert to UDF and Open'; do
    d="$services/$label.workflow/Contents"
    plutil -lint "$d/Info.plist" "$d/document.wflow"
done
if [[ ${UDFORA_TEST_AUTOMATOR:-0} == 1 ]]; then
    # Opt in only at a test console. This executes the actual Quick Action including its notification.
    mkdir "$scratch/selection"
    (
        cd "$scratch/selection"
        one="Apostrof 'İş & 100%'.txt"
        two="-Ölçüm #2.txt"
        printf 'Sentetik 12,40\n' >"$one"
        printf 'Synthetic 100.05\n' >"$two"
        shasum -a 256 -- "$one" "$two" > originals
        printf '%s\n' "$PWD/$one" "$PWD/$two" |
            /usr/bin/automator -i - "$services/Convert to UDF.workflow"
        shasum -a 256 -c originals
        "$cli" validate "$PWD/${one%.txt}.udf"
        "$cli" validate "$PWD/${two%.txt}.udf"
        unzip -p "./${one%.txt}.udf" content.xml | grep -F '12,40' >/dev/null
        unzip -p "./${two%.txt}.udf" content.xml | grep -F '100.05' >/dev/null
    )
fi
printf 'local test\n' >"$services/Convert to UDF.workflow/Contents/keep.txt"
"$cli" --lang en menu uninstall
test -f "$services/Convert to UDF.workflow/Contents/keep.txt"
test ! -f "$services/Convert to UDF.workflow/Contents/document.wflow"
test ! -e "$services/Convert to UDF and Open.workflow"
source="$scratch/İş & ücret #1 %.txt"
printf 'Udfora 12,40\n' >"$source"
cp "$source" "$scratch/original"
"$cli" --lang en convert --mode auto -- "$source"
cmp "$source" "$scratch/original"
"$cli" validate "${source%.txt}.udf"
cp "${source%.txt}.udf" "$scratch/saved"
if "$cli" --lang en convert --mode auto -- "$source"; then exit 1; fi
cmp "${source%.txt}.udf" "$scratch/saved"
cmp "$source" "$scratch/original"
printf '%s\n' 'Verified image, installed copy and isolated CLI. Check Finder visibility and Gatekeeper separately.'
