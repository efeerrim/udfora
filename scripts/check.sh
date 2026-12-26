#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Use a complete package name. Additional cargo test selectors follow the name.
set -euo pipefail
cd "$(dirname "$0")/.."
usage() {
    echo 'Usage: scripts/check.sh fast CRATE [--test TARGET [FILTER]] | full | extended CASES_FILE NEW_DIRECTORY' >&2
    exit 2
}
case "${1:-}" in
    fast|FAST)
        shift
        [[ ${1:-} =~ ^udfora-[a-z]+$ && -f crates/$1/Cargo.toml ]] || usage
        package=$1
        shift
        cargo fmt --all -- --check
        cargo check --locked -p "$package" --all-targets
        cargo clippy --locked -p "$package" --all-targets -- -D warnings
        targets=()
        if [[ -f crates/$package/src/lib.rs ]]; then targets+=(--lib); fi
        if [[ -f crates/$package/src/main.rs ]]; then targets+=(--bins); fi
        cargo test --locked -p "$package" "${targets[@]}"
        if (( $# )); then cargo test --locked -p "$package" "$@"; fi
        ;;
    full|FULL)
        [[ $# == 1 ]] || usage
        exec scripts/check-all.sh
        ;;
    extended|EXTENDED)
        [[ $# == 3 && -f $2 && ! -e $3 ]] || usage
        exec scripts/extended.sh "$2" "$3"
        ;;
    *) usage ;;
esac
