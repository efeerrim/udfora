#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the matching source on a Linux packaging host. Never archive a checkout wholesale.
set -euo pipefail
umask 077
fail() { printf '%s\n' "$1" >&2; exit 1; }
scoped=no
if [[ ${1:-} == --linux-windows && $# == 2 && $2 != --manifest ]]; then scoped=yes; shift; fi
[[ $# == 1 && -n $1 && $1 != --linux-windows ]] ||
    fail 'Usage / Kullanım  scripts/source-package.sh [--linux-windows] NEW_DIRECTORY | --manifest'
if [[ $1 == --manifest ]]; then
    out=${TMPDIR:-/tmp}
else
    mkdir -m 700 -- "$1"
    out=$(cd "$1" && pwd -P)
fi
cd "$(dirname "$0")/.."
project=$(pwd -P)
version=$(scripts/package-version.sh)
name="udfora-$version-source"
archive="$name.tar.gz"
if [[ $scoped == yes ]]; then archive="udfora-$version-linux-windows-source.tar.gz"; fi
work=$(mktemp -d "$out/.staging.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
files=(Cargo.toml Cargo.lock rustfmt.toml deny.toml .gitignore .gitattributes LICENSE NOTICE
       AGENTS.md CONTRIBUTING.md README.md README.en.md SECURITY.md THIRD-PARTY-NOTICES.md)
dirs=(.github crates docs LICENSES packaging scripts tests)
for directory in "${dirs[@]}"; do
    [[ -d $directory && ! -L $directory && $out != "$project/$directory"* ]] ||
        fail 'Invalid source directory / Geçersiz kaynak dizini'
done
find "${dirs[@]}" ! -type d -print0 | LC_ALL=C sort -z > "$work/list"
while IFS= read -r -d '' file; do
    case "$file" in
        */.*|*/target/*|*/node_modules/*|*/__pycache__/*) fail 'Unexpected local data / Beklenmeyen yerel veri' ;;
        crates/*.rs|crates/*/Cargo.toml|docs/*.md|LICENSES/*.txt|LICENSES/*.tsv|LICENSES/*.md|\
        .github/*.md|.github/*.yml|packaging/*.sh|packaging/*.ps1|packaging/*.nsi|packaging/*.md|\
        packaging/*.rc|packaging/*.manifest|packaging/*.in|packaging/*.desktop|packaging/*.xml|packaging/assets/udfora.svg|\
        packaging/linux/udfora.spec|packaging/assets/udfora.icns|\
        docs/brand/banner-light.svg|docs/brand/banner-dark.svg|docs/brand/social-preview.svg|docs/brand/social-preview.png|\
        docs/brand/win-tr.svg|docs/brand/win-en.svg|docs/brand/pardus-tr.svg|docs/brand/pardus-en.svg|\
        docs/brand/deb-tr.svg|docs/brand/deb-en.svg|docs/brand/rpm-tr.svg|docs/brand/rpm-en.svg|\
        docs/brand/linux-tr.svg|docs/brand/linux-en.svg|docs/images/nautilus-tr.png|\
        docs/images/context-tr.gif|docs/images/context-en.gif|docs/images/context-tr.png|docs/images/context-en.png|\
        docs/images/menu-tr.png|docs/images/menu-en.png|docs/images/pardus-install-tr.png|docs/images/pardus-install-en.png|\
        docs/images/preview-light-tr.png|docs/images/preview-dark-tr.png|\
        docs/images/preview-light-en.png|docs/images/preview-dark-en.png|\
        packaging/assets/udfora.png|packaging/assets/udfora.ico|scripts/*.sh|tests/*.rs|tests/*.md|\
        tests/golden/turkish_legal_petition.content.xml|tests/fixtures/alpha.heic|tests/fixtures/blocks.heic|\
        tests/fixtures/collection.heic|tests/fixtures/rotated.heic|tests/fixtures/thumbnail.heic) ;;
        *) fail 'Unreviewed source file type / İncelenmemiş kaynak dosyası türü' ;;
    esac
    files+=("$file")
done < "$work/list"
for file in "${files[@]}"; do
    [[ -f $file && ! -L $file && $file != *$'\n'* && $file != *$'\r'* ]] ||
        fail 'Invalid source file / Geçersiz kaynak dosyası'
done
if [[ $1 == --manifest ]]; then
    sha256sum -- "${files[@]}"
    exit 0
fi
source_tree="$work/$name"
mkdir -p "$source_tree/.cargo"
# Verify every registry package against Cargo.lock, including optional and target crates.
if [[ $scoped == yes ]]; then
    cargo run -j2 --locked --offline --quiet -p udfora-cli --example third_party_notices -- \
        "$work/notices" --linux-windows "$source_tree/registry"
else
    scripts/third-party-notices.sh "$work/notices"
fi
for file in "${files[@]}"; do
    mode=644
    if [[ -x $file && $file == *.sh ]]; then mode=755; fi
    install -Dm "$mode" "$file" "$source_tree/$file"
done
(
    cd "$source_tree"
    sha256sum -- "${files[@]}" > PROJECT-SHA256SUMS
    if [[ $scoped == yes ]]; then
        data=registry
        printf '%s\n' '[source.crates-io]' 'replace-with="offline"' '[source.offline]' \
            'local-registry="registry"' > .cargo/config.toml
        find .cargo/config.toml registry -type f -print0 | xargs -0 sha256sum -- | "$project/scripts/check-registry.sh"
        for target in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu x86_64-pc-windows-gnu \
            aarch64-pc-windows-gnullvm x86_64-pc-windows-msvc aarch64-pc-windows-msvc; do
            CARGO_HOME="$work/empty-cargo" cargo metadata -q --format-version 1 --no-default-features \
                --filter-platform "$target" --frozen > /dev/null
        done
    else
        data=vendor
        cargo vendor --manifest-path "$project/Cargo.toml" --locked --offline --versioned-dirs vendor > .cargo/config.toml
        grep -Fxq 'directory = "vendor"' .cargo/config.toml ||
            fail 'Non-portable vendor configuration / Taşınamayan bağımlılık yapılandırması'
        CARGO_HOME="$work/empty-cargo" cargo metadata --format-version 1 --all-features --frozen > /dev/null
    fi
    [[ -z $(find "$data" ! -type d ! -type f -print -quit) ]] ||
        fail 'Unexpected link in sources / Kaynakta beklenmeyen bağ'
    rustc -vV > BUILD-TOOLCHAIN.txt
    cargo -V >> BUILD-TOOLCHAIN.txt
    find . -type d -exec chmod 755 {} +
    find "$data" -type f -exec chmod u+rw,go+r,go-w {} +
    chmod 644 PROJECT-SHA256SUMS BUILD-TOOLCHAIN.txt .cargo/config.toml
)
# The project manifest and locked source data are checked separately.
scripts/source-package.sh --manifest > "$work/current"
cmp "$work/current" "$source_tree/PROJECT-SHA256SUMS"
tar --sort=name --format=posix --pax-option=delete=atime,delete=ctime \
    --mtime="@${SOURCE_DATE_EPOCH:-0}" --owner=0 --group=0 --numeric-owner \
    -C "$work" -cf - "$name" | gzip -n > "$work/$archive"
mv -- "$work/$archive" "$out/"
(cd "$out" && sha256sum "$archive" > SHA256SUMS)
echo "Offline source archive / Çevrimdışı kaynak paketi  $archive"
