#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Exercise the path guard on synthetic binary fragments, including NULs.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
file="$stage/test binary"
printf '\0%s\0%s\0' '/build/cargo/registry/src/synthetic/lib.rs' '/proc/home/root/run/tmp' > "$file"
scripts/package-rust.sh verify "$file"
for path in '/home/sample/.cargo/registry/src/dep/lib.rs' \
            'C:\Users\Sample Person\project\crates\core\src\lib.rs' \
            '/Users/Example User/Dev/src/main.rs' \
            '/Users/Example User/.rustup/toolchains/stable-aarch64-apple-darwin/lib/rustlib/aarch64-apple-darwin/lib/libstd.rlib(file.rcgu.o)' \
            "$HOME/Test file"; do
    printf '\0%s\0' "$path" > "$file"
    code=0
    scripts/package-rust.sh verify "$file" > "$stage/log" 2>&1 || code=$?
    [[ $code == 1 ]] || { echo 'Path guard failed / Yol denetimi başarısız' >&2; exit 1; }
    if grep -Fq "$path" "$stage/log"; then
        echo 'A build path was printed / Derleme yolu yazdırıldı' >&2
        exit 1
    fi
done
