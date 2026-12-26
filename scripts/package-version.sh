#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# One Cargo version, with the representations required by native package managers.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\([^"]*\)".*/\1/p' Cargo.toml)
number='(0|[1-9][0-9]{0,3})'
pattern="^${number}[.]${number}[.]$number(-beta[.]([1-9][0-9]{0,3}))?$"
if [[ ! $version =~ $pattern ]]; then
    echo 'Invalid version / Geçersiz sürüm' >&2
    exit 1
fi
# Reserve the highest revision for the final release of this marketing version.
build=${BASH_REMATCH[5]:-9999}
if [[ $version == *-beta.* && $build == 9999 ]]; then exit 1; fi
case ${1:-cargo} in
    check)
        shift
        (( $# > 0 )) || exit 2
        # Both binaries embed Cargo's version. Reject stale private builds before relabelling.
        for file in "$@"; do
            if [[ ! -s $file ]] || ! grep -aFq -- "$version" "$file"; then
                echo 'Rebuild both binaries / İki uygulamayı da güncel sürümle derleyin' >&2
                exit 1
            fi
        done ;;
    cargo) printf '%s\n' "$version" ;;
    linux) printf '%s\n' "${version/-beta./\~beta.}" ;;
    base) printf '%s\n' "${version%%-*}" ;;
    windows) printf '%s.%s\n' "${version%%-*}" "$build" ;;
    build) printf '%s\n' "$build" ;;
    *) exit 2 ;;
esac
