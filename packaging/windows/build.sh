#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Local, unsigned private testing only. Supply trusted release binaries for cross-host packaging.
set -euo pipefail
export LC_ALL=C TZ=UTC SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-1767225600}
umask 077
fail() { printf '%s\n' "$*" >&2; exit 1; }
[[ $# == 2 && -n $1 && ! -e $1 && ! -L $1 ]] ||
    fail 'Usage / Kullanım  packaging/windows/build.sh NEW_DIRECTORY x86_64|aarch64'
case $2 in
    x86_64) machine=8664 ;;
    aarch64) machine=aa64 ;;
    *) fail 'Unknown architecture / Bilinmeyen mimari' ;;
esac
arch=$2
case "$OSTYPE" in
    msys*|mingw*)
        PATH="$PATH:/c/Program Files (x86)/NSIS:/c/Program Files/NSIS:/c/Program Files/7-Zip"
        ;;
esac
command -v makensis >/dev/null || fail 'NSIS 3.09+ required / NSIS 3.09+ gerekli'
seven_zip=$(command -v 7z || true)
archive() {
    # Keep automatic staging timestamps and directory traversal order out of
    # the ZIPs. All paths here are private packaging inputs, never documents.
    find "$2" -type f -exec touch -d "@$SOURCE_DATE_EPOCH" {} +
    if command -v zip >/dev/null; then
        find "$2" -type f -print | sort | zip -Xq "$1" -@
    elif [[ -n $seven_zip ]]; then
        "$seven_zip" a -tzip -mx=5 "$1" "$2" >/dev/null
    else
        fail 'zip or 7-Zip required / zip ya da 7-Zip gerekli'
    fi
    if [[ -n $seven_zip ]]; then
        "$seven_zip" t "$1" >/dev/null
    elif command -v unzip >/dev/null; then
        unzip -tq "$1" >/dev/null
    fi
}
# Check DOS signature, PE signature, CPU and optional-header magic before labelling a package.
pe_bytes() { od -An -tx1 -N "$3" -j "$2" "$1" | tr -d ' \n'; }
check_binary() {
    local offset
    [[ -f $1 && $(pe_bytes "$1" 0 2) == 4d5a ]] || fail 'Expected an EXE / EXE dosyası gerekli'
    offset=$(od -An -tu4 -N4 -j60 "$1" | tr -d ' \n')
    [[ $offset =~ ^[0-9]+$ && $(pe_bytes "$1" "$offset" 4) == 50450000 &&
        $(od -An -tx2 -N2 -j "$((offset+4))" "$1" | tr -d ' \n') == "$machine" &&
        $(pe_bytes "$1" "$((offset+24))" 2) == 0b02 ]] ||
        fail 'Wrong architecture or invalid PE32+ / Mimari yanlış veya PE32+ geçersiz'
    if ! LC_ALL=C grep -aFq 'io.github.udfora.application' "$1" ||
       ! LC_ALL=C grep -aFq 'longPathAware' "$1"; then
        fail 'Link udfora.rc before packaging / Paketlemeden önce udfora.rc dosyasını bağlayın'
    fi
}
mkdir -- "$1"
out=$(cd "$1" && pwd)
work=$(mktemp -d "$out/.stage.XXXXXXXX")
trap 'find "$work" -depth -delete' EXIT
cd "$(dirname "$0")/../.."
version=$(scripts/package-version.sh)
file_version=$(scripts/package-version.sh windows)
grep -Fq "version=\"$file_version\"" packaging/windows/udfora.manifest || fail 'Check udfora.manifest version'
name="Udfora-$version-$arch"
if [[ -n ${UDFORA_BIN_DIR:-} ]]; then
    bin=$UDFORA_BIN_DIR
else
    target="$arch-pc-windows-msvc"
    rc=$(command -v rc.exe || true)
    if [[ -z $rc ]]; then
        for candidate in "/c/Program Files (x86)/Windows Kits/10/bin"/10.*/x64/rc.exe; do
            if [[ -f $candidate ]]; then rc=$candidate; fi
        done
    fi
    [[ -n $rc ]] || fail 'Windows SDK required / Windows SDK gerekli'
    res=$(cygpath -aw "$work/udfora.res")
    (cd packaging/windows && MSYS2_ARG_CONV_EXCL='*' "$rc" /nologo /fo "$res" udfora.rc)
    for exe in udfora udfora-desktop; do
        pkg=udfora-cli
        if [[ $exe == udfora-desktop ]]; then pkg=udfora-desktop; fi
        # The resource already contains RT_MANIFEST. Limit flags to the final executable.
        MSYS2_ARG_CONV_EXCL='*' scripts/package-rust.sh rustc --locked --offline --release --no-default-features \
            --target "$target" -p "$pkg" --bin "$exe" -- \
            -C "link-arg=$res" -C "link-arg=/MANIFEST:NO"
    done
    bin="${CARGO_TARGET_DIR:-target}/$target/release"
fi
mkdir "$work/Udfora"
for exe in udfora.exe udfora-desktop.exe; do
    check_binary "$bin/$exe"
    scripts/package-rust.sh verify "$bin/$exe"
    scripts/package-version.sh check "$bin/$exe"
    cp "$bin/$exe" "$work/Udfora/"
done
if [[ -n ${UDFORA_NOTICES_DIR:-} ]]; then
    cp -R "$UDFORA_NOTICES_DIR" "$work/licenses"
else
    scripts/package-notices.sh "$work/licenses"
fi
if [[ -n ${UDFORA_TOOLCHAIN_NOTICES:-} ]]; then
    [[ -d $UDFORA_TOOLCHAIN_NOTICES && ! -L $UDFORA_TOOLCHAIN_NOTICES &&
       -z $(find "$UDFORA_TOOLCHAIN_NOTICES" ! -type d ! -type f -print -quit) ]] ||
        fail 'Check toolchain notices / Derleyici bildirimlerini denetleyin'
    mkdir "$work/licenses/toolchain"
    cp -R "$UDFORA_TOOLCHAIN_NOTICES/." "$work/licenses/toolchain/"
fi
[[ -z $(find "$work/licenses" -type l -print -quit) ]] || fail 'Links in notices / Bildirimlerde bağlantı'
for file in LICENSE NOTICE THIRD-PARTY-NOTICES.md LICENSES/Apache-2.0.txt \
    docs/LICENSING.md dependencies/packages.tsv dependencies/files.tsv dependencies/REVIEW.tsv; do
    [[ -s "$work/licenses/$file" ]] || fail "Missing notice / Eksik bildirim  $file"
done
for file in LICENSE NOTICE THIRD-PARTY-NOTICES.md LICENSES/third-party/ASSESSMENT.tsv; do
    cmp "$file" "$work/licenses/$file"
done
cp packaging/assets/udfora.ico packaging/windows/README.md "$work/Udfora/"
cp "$work/licenses/LICENSE" "$work/Udfora/LICENSE.txt"
cp "$work/licenses/NOTICE" "$work/Udfora/NOTICE.txt"
cp "$work/licenses/THIRD-PARTY-NOTICES.md" "$work/Udfora/"
cp packaging/windows/installer.nsi "$work/"
(
    cd "$work"
    archive Udfora/licenses.zip licenses
    archive "$name-portable-unsigned.zip" Udfora
    makensis -V3 -WX -INPUTCHARSET UTF8 "-DVERSION=$version" "-DFILEVERSION=$file_version" "-DARCH=$arch" installer.nsi
    test -s "$name-setup-unsigned.exe"
    if [[ -n $seven_zip ]]; then
        "$seven_zip" t "$name-setup-unsigned.exe" >/dev/null
        for package in "$name-setup-unsigned.exe" "$name-portable-unsigned.zip"; do
            for file in udfora.exe udfora-desktop.exe licenses.zip; do
                "$seven_zip" e -so "$package" "-ir!$file" | cmp "Udfora/$file" -
            done
        done
        echo 'Binary and notice archive contents verified / İkililer ve bildirimler doğrulandı'
    fi
    sha256sum "$name-setup-unsigned.exe" "$name-portable-unsigned.zip" > SHA256SUMS
    mv "$name-setup-unsigned.exe" "$name-portable-unsigned.zip" SHA256SUMS "$out/"
)
printf '%s\n' 'Unsigned private test packages / İmzasız özel deneme paketleri'
