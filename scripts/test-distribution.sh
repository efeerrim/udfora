#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Exercise the assembly gate with a tiny private tree and placeholder payloads.
set -euo pipefail
export LC_ALL=C
umask 077
cd "$(dirname "$0")/.."
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
repo="$stage/test source"
out="$stage/private packages"
mkdir -p "$repo"/{scripts,crates,docs,LICENSES/third-party,packaging,tests,.github}
cp scripts/{package-version,source-package,verify-dist,check-registry}.sh "$repo/scripts"
cd "$repo"
touch Cargo.lock rustfmt.toml deny.toml .gitignore .gitattributes LICENSE NOTICE AGENTS.md \
      CONTRIBUTING.md README.md README.en.md SECURITY.md THIRD-PARTY-NOTICES.md
for bad in 1.2.3-beta.0 1.2.3-beta.01 1.2.3-beta.9999 1.2.3-beta.1+local ../1.2.3; do
    printf 'version = "%s"\n' "$bad" > Cargo.toml
    if scripts/package-version.sh > /dev/null 2>&1; then exit 1; fi
done
printf 'version = "1.2.3-beta.4"\n' > Cargo.toml
test "$(scripts/package-version.sh)" = 1.2.3-beta.4
test "$(scripts/package-version.sh base)" = 1.2.3
test "$(scripts/package-version.sh build)" = 4
test "$(scripts/package-version.sh linux)" = 1.2.3~beta.4
test "$(scripts/package-version.sh windows)" = 1.2.3.4
printf '\0%s\0' '1.2.3-beta.4' > "$stage/current"
printf '\0%s\0' '1.2.3-beta.3' > "$stage/old"
scripts/package-version.sh check "$stage/current"
if scripts/package-version.sh check "$stage/current" "$stage/old" 2>/dev/null; then exit 1; fi
if command -v dpkg >/dev/null; then dpkg --compare-versions "$(scripts/package-version.sh linux)" lt 1.2.3; fi
printf 'version = "1.2.3"\n' > Cargo.toml
test "$(scripts/package-version.sh linux)" = 1.2.3
test "$(scripts/package-version.sh windows)" = 1.2.3.9999
printf 'test\n' > docs/example.md
mkdir -p docs/images docs/brand packaging/assets
touch docs/images/context-tr.gif docs/brand/banner-light.svg packaging/assets/udfora.icns
# A private screenshot must not slip in alongside the reviewed illustrations.
touch docs/images/private.png
if scripts/source-package.sh --manifest >/dev/null 2>&1; then exit 1; fi
rm docs/images/private.png
ledger=LICENSES/third-party/ASSESSMENT.tsv
printf 'package\treview_item\tcrate_sha256\tpackage_scope\tdisposition\tbasis_and_action\nname\tfile\tsha\tall\thold\tcheck\n' > "$ledger"
mkdir -p "$out"/{linux-x64,linux-arm64,windows-x64,windows-arm64,source,macos}
sample() {
    local dir=$1
    shift
    (cd "$out/$dir"
     for file in "$@"; do printf '%s\n' "$file" > "$file"; done
     sha256sum -- "$@" > SHA256SUMS)
}
sample linux-x64 udfora-1.2.3-linux-amd64.tar.gz udfora_1.2.3_amd64.deb udfora-1.2.3-1.x86_64.rpm
sample linux-arm64 udfora-1.2.3-linux-arm64.tar.gz udfora_1.2.3_arm64.deb udfora-1.2.3-1.aarch64.rpm
sample windows-x64 Udfora-1.2.3-x86_64-{setup-unsigned.exe,portable-unsigned.zip}
sample windows-arm64 Udfora-1.2.3-aarch64-{setup-unsigned.exe,portable-unsigned.zip}
sample macos Udfora-1.2.3-universal-unsigned.dmg
name=udfora-1.2.3-source
scripts/source-package.sh --manifest > PROJECT-SHA256SUMS
archive() {
    tar -czf "$out/source/$name.tar.gz" --transform "s|^./|$name/|" .
    (cd "$out/source" && sha256sum -- "$name.tar.gz" > SHA256SUMS)
}
expect() {
    local expected=$1 status=0
    shift
    local option=()
    if [[ ${1:-} == --linux-windows ]]; then option+=("$1"); shift; fi
    scripts/verify-dist.sh "${option[@]}" "$out" "$@" > "$stage/index" 2> "$stage/log" || status=$?
    if [[ $status != "$expected" ]]; then
        cat "$stage/log" >&2
        echo "Expected / Beklenen $expected, actual / sonuç $status" >&2
        exit 1
    fi
    if (( status != 0 )); then test ! -s "$stage/index"; fi
}
archive
expect 0
(cd "$out" && sha256sum --quiet --check "$stage/index")
cp "$stage/index" "$out/SHA256SUMS"
expect 0
printf 'stale\n' >> "$out/SHA256SUMS"
expect 1
rm "$out/SHA256SUMS"
expect 3 --check-holds
touch "$out/.extra"
expect 1
rm "$out/.extra"
ln -s "$out/linux-x64" "$out/checks"
expect 1
unlink "$out/checks"
printf 'stale\n' > docs/example.md
expect 1
archive
printf 'test\n' > docs/example.md
# The internal manifest and the outer digest look right. A source file was altered.
expect 1
archive
expect 0
# A separate Mac snapshot can have obligations absent from today's workspace.
cp "$out/source/$name.tar.gz" "$out/macos/udfora-1.2.3-macos-source.tar.gz"
sha256sum Cargo.toml Cargo.lock | sort > "$out/macos/BUILD-SHA256SUMS"
mac_index() {
    (cd "$out/macos" && sha256sum -- *.dmg *.tar.gz BUILD-SHA256SUMS > SHA256SUMS)
}
mac_index
sed -i 's/hold/notice/' "$ledger"
scripts/source-package.sh --manifest > PROJECT-SHA256SUMS
archive
expect 0
expect 3 --check-holds
sha256sum Cargo.lock > "$out/macos/BUILD-SHA256SUMS"
mac_index
expect 1
rm "$out/macos/"*.tar.gz "$out/macos/BUILD-SHA256SUMS"
(cd "$out/macos" && sha256sum -- *.dmg > SHA256SUMS)
expect 0 --check-holds
printf 'changed\n' >> "$out/macos/Udfora-1.2.3-universal-unsigned.dmg"
expect 1
# The reduced source option requires a different, reviewed registry and excludes macOS.
mv "$out/macos" "$stage/macos"
mv "$out/source/$name.tar.gz" "$stage/source.tar.gz"
mkdir -p registry .cargo
printf 'local registry\n' > .cargo/config.toml
printf 'sample\n' > registry/name.crate
scoped_archive() {
    local file=udfora-1.2.3-linux-windows-source.tar.gz
    scripts/source-package.sh --manifest > PROJECT-SHA256SUMS
    tar -czf "$out/source/$file" --transform "s|^./|$name/|" .
    (cd "$out/source" && sha256sum -- "$file" > SHA256SUMS)
}
{
    printf 'cargo_lock_sha256\tregistry_manifest_sha256\n'
    printf '%s\t%s\n' "$(sha256sum Cargo.lock | cut -d' ' -f1)" \
        "$(sha256sum .cargo/config.toml registry/name.crate | sha256sum | cut -d' ' -f1)"
} > LICENSES/third-party/linux-windows.tsv
scoped_archive
expect 0 --linux-windows --check-holds
expect 1 --check-holds
sed -i 's/notice/hold/' "$ledger"
scoped_archive
expect 3 --linux-windows --check-holds
sed -i 's/^name/other/' "$ledger"
scoped_archive
expect 0 --linux-windows --check-holds
mv "$stage/macos" "$out/macos"
expect 1 --linux-windows --check-holds
mv "$out/macos" "$stage/macos"
printf 'unreviewed' > registry/other.crate
scoped_archive
expect 1 --linux-windows --check-holds
printf 'Package integrity checks passed / Paket bütünlük denetimleri geçti.\n'
