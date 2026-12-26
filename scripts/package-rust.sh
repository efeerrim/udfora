#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Run from the workspace root. Packaging must not reveal the builder's login in panic locations.
set -euo pipefail

case ${1:-} in
    verify)
        shift
        (( $# > 0 )) || exit 2
        for file in "$@"; do
            [[ -f $file && -s $file ]] || exit 2
            # Also check externally supplied binaries. Do not print a matching path.
            # Rust pools adjacent literals, including the sandbox's /proc, /home,
            # /root and /run. Check real local prefixes and foreign build paths.
            paths=(-e "$HOME/" -e "$(pwd -P)/")
            case "$OSTYPE" in
                msys*|mingw*)
                    paths+=(-e "$(cygpath -aw "$HOME")\\" -e "$(cygpath -am "$HOME")/") ;;
            esac
            pattern='(/home/|/Users/|[A-Za-z]:[\\/]Users[\\/])[^/\\[:cntrl:]]+[\\/]([^/\\[:cntrl:]]+[\\/])*(\.cargo|\.rustup|registry|src|crates|target)[\\/]'
            private=no
            if LC_ALL=C grep -aiFq "${paths[@]}" -- "$file"; then
                private=yes
            else
                [[ $? -eq 1 ]] || exit 2
            fi
            # The upstream LLVM MinGW runtime has a fixed public CI path in libunwind.
            # Match that single directory, never a username or a general runner prefix.
            matches=$(LC_ALL=C grep -aiEo "$pattern" -- "$file" || [[ $? -eq 1 ]])
            while IFS= read -r path; do
                case "$path" in
                    ''|/home/runner/work/llvm-mingw/llvm-mingw/llvm-project/libunwind/src/) ;;
                    *) private=yes; break ;;
                esac
            done <<<"$matches"
            if [[ $private == yes ]]; then
                echo 'Rebuild with scripts/package-rust.sh. Private paths found in executable.' >&2
                echo 'Özel dizin yolu bulundu. scripts/package-rust.sh ile yeniden derleyin.' >&2
                exit 1
            fi
        done
        exit 0 ;;
    build|rustc) ;;
    *) echo 'Usage / Kullanım  scripts/package-rust.sh build|rustc|verify ...' >&2; exit 2 ;;
esac

# Use Cargo's unit separator so spaces and shell metacharacters stay inside a single flag.
flags=${CARGO_ENCODED_RUSTFLAGS:-}
append_flag() {
    if [[ -n $flags ]]; then flags+=$'\x1f'; fi
    flags+=$1
}
if [[ -z $flags && -n ${RUSTFLAGS:-} ]]; then
    # Cargo splits plain RUSTFLAGS on whitespace, without shell expansion.
    read -r -a prior <<<"$RUSTFLAGS"
    for flag in "${prior[@]}"; do append_flag "$flag"; done
fi
remap() {
    local src=$1 dest=$2
    [[ -n $src && $src != / ]] || return 0
    case "$OSTYPE" in
        msys*|mingw*)
            append_flag "--remap-path-prefix=$(cygpath -aw "$src")=$dest"
            append_flag "--remap-path-prefix=$(cygpath -am "$src")=$dest" ;;
        *) append_flag "--remap-path-prefix=$src=$dest" ;;
    esac
}
remap "${HOME:-}" /build/home
remap "${USERPROFILE:-}" /build/profile
remap "$(pwd -P)" /build/udfora
remap "${CARGO_HOME:-$HOME/.cargo}" /build/cargo
if [[ -n ${CARGO_TARGET_DIR:-} ]]; then remap "$CARGO_TARGET_DIR" /build/target; fi
export CARGO_ENCODED_RUSTFLAGS=$flags
export MSYS2_ENV_CONV_EXCL="CARGO_ENCODED_RUSTFLAGS;${MSYS2_ENV_CONV_EXCL:-}"
# Some Darwin toolchains ship rust-objcopy under rustlib/<host>/bin but
# install libLLVM only at the toolchain root. Without it stripping can
# fail with a warning and leave private N_OSO paths in a successful build.
# Limit the search path to this build. Never edit a toolchain or its rpaths.
if [[ $OSTYPE == darwin* ]]; then
    llvm=$("${RUSTC:-rustc}" --print sysroot)/lib
    if [[ $llvm == /* && $llvm != *:* && -f $llvm/libLLVM.dylib ]]; then
        export DYLD_LIBRARY_PATH="$llvm${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}"
    fi
fi
exec cargo "$@"
