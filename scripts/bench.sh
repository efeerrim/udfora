#!/usr/bin/env bash
# Measures one conversion per document and prints a Markdown table.
# Usage: scripts/bench.sh <folder> [udfora convert options, for example --mode visual]
#
# UDFORA_BIN   program to measure (default: target/release/udfora)
# BENCH_OUT    file for the table (default: standard output)
#
# Time and peak memory come from GNU time and cover LibreOffice when a conversion starts it; peak
# memory is that of the largest single process. Temporary disk use does not include the result and is
# sampled every 50 ms, so very short peaks can be missed. The documents are only read; results go to
# a temporary folder.
set -euo pipefail

usage() {
  echo "usage: scripts/bench.sh <folder> [udfora convert options]" >&2
  exit 2
}

[ $# -ge 1 ] && [ -d "$1" ] || usage
folder=$1
shift
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${UDFORA_BIN:-$root/target/release/udfora}
if [ ! -x "$bin" ]; then
  echo "$bin was not found; run: cargo build --release -p udfora-cli" >&2
  exit 1
fi
if [[ $(/usr/bin/time --version 2>&1 || true) != *GNU* ]]; then
  echo "GNU time is needed at /usr/bin/time" >&2
  exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/tmp" "$work/out"

used_kib() { du -sk "$work/tmp" 2>/dev/null | cut -f1; }
mib() { awk -v kib="$1" 'BEGIN {printf "%.1f", kib / 1024}'; }

table() {
  echo "| Document | Source (MiB) | Exit code | Time (s) | Peak memory (MiB) | Peak temporary disk (MiB) | UDF (MiB) |"
  echo "| --- | ---: | ---: | ---: | ---: | ---: | ---: |"
  local source name before peak now pid status seconds memory size label
  while IFS= read -r -d '' source; do
    name=$(basename "$source")
    before=$(used_kib)
    peak=$before
    TMPDIR="$work/tmp" /usr/bin/time -v -o "$work/time" \
      "$bin" convert "$@" --output "$work/out/result.udf" -- "$source" >/dev/null 2>&1 &
    pid=$!
    while kill -0 "$pid" 2>/dev/null; do
      now=$(used_kib)
      [ "$now" -gt "$peak" ] && peak=$now
      sleep 0.05
    done
    status=0
    wait "$pid" || status=$?
    seconds=$(awk -F': ' '/Elapsed/ {n = split($NF, p, ":"); s = 0; for (i = 1; i <= n; i++) s = s * 60 + p[i]; printf "%.2f", s}' "$work/time")
    memory=$(awk -F': ' '/Maximum resident/ {print $NF}' "$work/time")
    size=-
    if [ -f "$work/out/result.udf" ]; then
      size=$(mib "$(du -k "$work/out/result.udf" | cut -f1)")
      rm -f "$work/out/result.udf"
    fi
    label=${name//|/\\|}
    echo "| $label | $(mib "$(du -k "$source" | cut -f1)") | $status | $seconds | $(mib "$memory") | $(mib $((peak - before))) | $size |"
  done < <(find "$folder" -maxdepth 1 -type f ! -name '.*' ! -iname '*.udf' -print0 | sort -z)
}

{
  echo "\`$("$bin" --version)\`, options: \`${*:-none}\`, $(uname -srm)"
  echo
  table "$@"
} | if [ -n "${BENCH_OUT:-}" ]; then tee "$BENCH_OUT"; else cat; fi
