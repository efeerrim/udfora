#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Produce the complete Cargo.lock superset. Do not fetch anything during packaging.
set -eu
if [ "$#" -ne 1 ] || [ -z "$1" ]; then
    printf '%s\n' 'Usage / Kullanım  scripts/third-party-notices.sh OUTPUT_DIR' >&2
    exit 2
fi
case "$1" in
    /*) out=$1 ;;
    *)  out=$PWD/$1 ;;
esac
CDPATH='' cd -P -- "$(dirname -- "$0")/.."
exec cargo run -j2 --locked --offline --quiet -p udfora-cli --example third_party_notices -- "$out"
