#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Explicitly selected synthetic documents only. Never scan a user folder.
# TSV columns: case, mode, source path, sampled view count, optional known input + UDF digests.
set -euo pipefail
umask 077
[[ $# == 2 && -f $1 && ! -e $2 ]] || exit 2
root=$(cd "$(dirname "$0")/.." && pwd)
if [[ -z ${UDFORA_BIN:-} ]]; then
    cargo build --release --locked -p udfora-cli
    bin=${CARGO_TARGET_DIR:-"$root/target"}/release/udfora
else
    bin=$UDFORA_BIN
fi
[[ -x $bin ]]
mkdir -m 700 -- "$2"
out=$(cd "$2" && pwd)
sha256sum < "$bin" > "$out/build.sha256"
count=0
while IFS=$'\t' read -r name mode source views old_input old_udf rest || [[ -n ${name:-} ]]; do
    [[ -n $name && $name != '#'* ]] || continue
    if [[ ! $name =~ ^[a-zA-Z0-9][a-zA-Z0-9_-]*$ || ! $mode =~ ^(auto|visual|editable)$ ||
          ! -f $source || ! $views =~ ^(0|[1-9][0-9]{0,2})$ || -n $rest ]]; then
        echo 'Invalid case or missing synthetic source.' >&2
        exit 2
    fi
    if [[ -n $old_input || -n $old_udf ]]; then
        [[ $old_input =~ ^[0-9a-f]{64}$ && $old_udf =~ ^[0-9a-f]{64}$ ]] ||
            { echo 'Expected two SHA-256 digests / İki SHA-256 özeti gerekli' >&2; exit 2; }
    fi
    dir=$out/$name
    mkdir -m 700 -- "$dir"
    sha256sum < "$source" > "$dir/source.sha256"
    if [[ -n $old_input && $(cut -d' ' -f1 "$dir/source.sha256") != "$old_input" ]]; then
        echo "$name input changed / kaynak değişti" >&2
        exit 1
    fi
    LC_ALL=C /usr/bin/time -f 'seconds=%e\nuser=%U\nsystem=%S\nmax_process_kib=%M\nfs_output_blocks=%O' \
        -o "$dir/time.txt" "$bin" --json convert --mode "$mode" -o "$dir/output.udf" -- "$source" > "$dir/result.json"
    sha256sum < "$source" | cmp - "$dir/source.sha256"
    "$bin" --json validate "$dir/output.udf" > "$dir/validation.json"
    sha256sum < "$dir/output.udf" > "$dir/output.sha256"
    if [[ -n $old_udf && $(cut -d' ' -f1 "$dir/output.sha256") != "$old_udf" ]]; then
        echo "$name UDF changed, compare again / UDF değişti, yeniden karşılaştırın" >&2
        exit 1
    fi
    if (( views )); then
        "$root/scripts/uyap-capture.sh" "$dir/output.udf" "$dir/editor" "$views"
    fi
    printf '%s\t%s\t%s\t%s\n' "$name" "$mode" "$views" "${old_udf:-uncompared}" >> "$out/completed.tsv"
    ((count+=1))
done < "$1"
(( count > 0 ))
echo "Completed $count conversion checks. Inspect the selected editor views against the originals."
