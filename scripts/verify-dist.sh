#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Local verification on the Linux assembly host. Never upload, sign or publish.
set -euo pipefail
export LC_ALL=C
umask 077
fail() { printf '%s\n' "$*" >&2; exit 1; }
scoped=no
if [[ ${1:-} == --linux-windows ]]; then scoped=yes; shift; fi
[[ $# == 1 || ( $# == 2 && $2 == --check-holds ) ]] ||
    fail 'Usage / Kullanım  scripts/verify-dist.sh [--linux-windows] PACKAGE_DIRECTORY [--check-holds]'
[[ -d $1 && ! -L $1 ]] || fail 'Expected package directory / Paket dizini gerekli'
root=$(cd "$1" && pwd -P)
cd "$(dirname "$0")/.."
v=$(scripts/package-version.sh)
linux_version=$(scripts/package-version.sh linux)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

# Check complete file names, including unexpected hidden files or line breaks.
check_names() {
    printf '%s\0' "$@" | sort -z > "$work/expected"
    find . -mindepth 1 -maxdepth 1 -printf '%f\0' | sort -z | cmp "$work/expected" - >&2
}

# Recompute the manifest from expected names. Never interpret paths in a supplied checksum file.
group() {
    local dir=$1 name
    shift
    [[ -d $root/$dir && ! -L $root/$dir ]] || fail "Missing group / Eksik grup  $dir"
    (
        cd "$root/$dir"
        for name in "$@" SHA256SUMS; do
            [[ -f $name && ! -L $name && -s $name ]] || fail "Invalid file / Geçersiz dosya  $dir/$name"
        done
        check_names "$@" SHA256SUMS
        sha256sum -- "$@" | sort > "$work/calculated"
        sort SHA256SUMS | cmp "$work/calculated" - >&2
        sed "s@  @  $dir/@" "$work/calculated" >> "$work/index"
        sha256sum SHA256SUMS | sed "s@  @  $dir/@" >> "$work/index"
    )
}

# Hash the actual first-party files without writing archive paths to disk.
# Cargo verifies vendor checksums in the separate frozen build exercise.
snapshot() {
    local archive=$1 prefix="udfora-$v-source" stream data=vendor
    # The scoped digest covers every registry byte. Links are never source inputs.
    tar -tvzf "$archive" | awk 'substr($0,1,1) !~ /^[-d]$/ {bad=1} END{exit bad}' ||
        fail 'Unexpected archive member / Beklenmeyen arşiv girdisi'
    tar -xOzf "$archive" "$prefix/PROJECT-SHA256SUMS" > "$work/source"
    sort "$work/source" > "$work/expected-source"
    stream=$(cat <<'SHELL'
case "$TAR_FILENAME" in
    "$EXPECTED_ROOT"/*) name=${TAR_FILENAME#*/} ;;
    *) exit 1 ;;
esac
hash=$(sha256sum) || exit 1
printf '%s  %s\n' "${hash%% *}" "$name"
SHELL
)
    if [[ $scoped == yes ]]; then
        data=registry
        EXPECTED_ROOT="$prefix" tar -xzf "$archive" --to-command="$stream" \
            "$prefix/registry" "$prefix/.cargo/config.toml" | scripts/check-registry.sh
    fi
    EXPECTED_ROOT="$prefix" tar -xzf "$archive" --anchored --exclude="$prefix/$data" \
        --exclude="$prefix/BUILD-TOOLCHAIN.txt" --exclude="$prefix/PROJECT-SHA256SUMS" \
        --exclude="$prefix/.cargo/config.toml" --to-command="$stream" |
        sort | cmp "$work/expected-source" - >&2
}

ledger=LICENSES/third-party/ASSESSMENT.tsv
ledgers=("$ledger")
dirs=(source linux-x64 linux-arm64 windows-x64 windows-arm64)
source_name="udfora-$v-source.tar.gz"
if [[ $scoped == yes ]]; then
    source_name="udfora-$v-linux-windows-source.tar.gz"
else
    dirs+=(macos)
fi
group source "$source_name"
snapshot "$root/source/$source_name"
scripts/source-package.sh --manifest > "$work/local"
cmp "$work/source" "$work/local" >&2
for platform in x64 arm64; do
    case $platform in
        x64) cpu=x86_64; deb=amd64 ;;
        arm64) cpu=aarch64; deb=arm64 ;;
    esac
    group "linux-$platform" "udfora-$v-linux-$deb.tar.gz" "udfora_${linux_version}_$deb.deb" "udfora-$linux_version-1.$cpu.rpm"
    group "windows-$platform" "Udfora-$v-$cpu-setup-unsigned.exe" "Udfora-$v-$cpu-portable-unsigned.zip"
done
# An earlier, device-tested DMG may have its own corresponding source.
mac_source="udfora-$v-macos-source.tar.gz"
if [[ $scoped == yes ]]; then
    [[ ! -e $root/macos && ! -L $root/macos ]] || fail 'Unexpected macOS files / Beklenmeyen macOS dosyaları'
elif [[ -e $root/macos/$mac_source || -L $root/macos/$mac_source ]]; then
    [[ $v != *-beta.* ]] || fail 'One beta source required / Tek bir beta kaynağı gerekli'
    group macos "Udfora-$v-universal-unsigned.dmg" "$mac_source" BUILD-SHA256SUMS
    snapshot "$root/macos/$mac_source"
    sort -cu "$root/macos/BUILD-SHA256SUMS"
    comm -23 "$root/macos/BUILD-SHA256SUMS" "$work/expected-source" > "$work/missing"
    [[ ! -s $work/missing ]] || fail 'Mac input mismatch / Mac girdileri eşleşmedi'
    # The receipt may also contain tests. It must include the actual build inputs.
    grep -E '  (Cargo\.(lock|toml)|crates/[^/]+/(Cargo\.toml|build\.rs|src/.*)|packaging/(macos/.*|assets/udfora\.png)|scripts/package-rust\.sh)$' \
        "$work/expected-source" > "$work/required"
    comm -23 "$work/required" "$root/macos/BUILD-SHA256SUMS" > "$work/omitted"
    [[ ! -s $work/omitted ]] || fail 'Incomplete Mac build inputs / Mac derleme girdileri eksik'
    tar -xOzf "$root/macos/$mac_source" "udfora-$v-source/$ledger" > "$work/mac-ledger"
    ledgers+=("$work/mac-ledger")
    printf 'Separate Mac source / Mac için ayrı kaynak arşivi\n' >&2
else
    group macos "Udfora-$v-universal-unsigned.dmg"
fi
if [[ $scoped == no && ( -e $root/checks || -L $root/checks ) ]]; then
    dirs+=(checks)
    group checks "Udfora-Print-checks-$v.zip" "Udfora-UYAP-checks-$v.zip" "Udfora-Windows-checks-$v.zip"
fi

if [[ -e $root/SHA256SUMS || -L $root/SHA256SUMS ]]; then
    [[ -f $root/SHA256SUMS && ! -L $root/SHA256SUMS ]] || fail 'Invalid index / Geçersiz dizin özeti'
    dirs+=(SHA256SUMS)
fi
(cd "$root" && check_names "${dirs[@]}")

sort -k2,2 "$work/index" > "$work/sorted"
if [[ -f $root/SHA256SUMS ]]; then
    cmp "$work/sorted" "$root/SHA256SUMS" >&2 ||
        fail 'Package index mismatch / Paket özeti uyuşmuyor'
fi

# A clean integrity check has no bearing on the right to redistribute.
# The same locked item in two snapshots counts once. Keep either snapshot's hold.
holds=$(awk -F '\t' '
    FNR == 1 {
        if ($0 != "package\treview_item\tcrate_sha256\tpackage_scope\tdisposition\tbasis_and_action") exit 1
        headers++
        next
    }
    NF != 6 || ($5 != "hold" && $5 != "source" && $5 != "notice") {exit 1}
    $5 == "hold" && !seen[$1,$2,$3]++ {n++}
    END {if (headers != ARGC-1) exit 1; print n+0}
' "${ledgers[@]}") || fail 'Invalid license assessment / Geçersiz lisans değerlendirmesi'
if (( holds )); then
    printf 'Open license records / Açık lisans kayıtları  %s\n' "$holds" >&2
    if [[ $scoped == yes ]]; then
        # check-registry.sh matched the approved archive set and rejected every held crate.
        printf 'Held sources excluded / Bekleyen kaynaklar dışarıda\n' >&2
    elif [[ ${2:-} == --check-holds ]]; then
        exit 3
    fi
fi
printf 'Private verification only / Yalnız özel deneme\n' >&2
cat "$work/sorted"
