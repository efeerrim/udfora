#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Read actual file digests from the Linux/Windows source tree or the archive stream.
set -euo pipefail
export LC_ALL=C
umask 077
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
sort -k2,2 > "$work/receipt"
{
    printf 'cargo_lock_sha256\tregistry_manifest_sha256\n'
    printf '%s\t%s\n' "$(sha256sum Cargo.lock | cut -d' ' -f1)" "$(sha256sum "$work/receipt" | cut -d' ' -f1)"
} | cmp - LICENSES/third-party/linux-windows.tsv >&2 || {
    echo 'Review changed registry inputs / Değişen paket dizinini inceleyin' >&2
    exit 1
}
# The decision ledger can change independently of the dependency lock.
awk -F '\t' '
    NR == FNR {
        if (FNR > 1 && $5 == "hold") blocked["registry/" $1 ".crate"] = 1
        next
    }
    {
        file = substr($0, 67)
        if (file in blocked || file ~ /^registry\/zune-heic-[0-9]/) {
            print "Blocked source / Dağıtımı bekleyen kaynak  " file > "/dev/stderr"
            exit 3
        }
    }
' LICENSES/third-party/ASSESSMENT.tsv "$work/receipt"
