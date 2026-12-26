#!/usr/bin/env bash
# Runs every local quality gate; the counterpart of .github/workflows/ci.yml.
# Usage: scripts/check.sh full
#
# Checks that do not compile run next to the compile chain. Clippy and the tests share one target
# folder, which cargo locks, so running those side by side would only add waiting. All checks run
# to the end; the script fails if any of them failed.
# shellcheck disable=SC2329 # the checks are functions that start() calls
set -euo pipefail
cd "$(dirname "$0")/.."

umask 077
if [[ -n ${UDFORA_CHECK_LOGS:-} ]]; then
  # Never merge a new run with an old or user-created evidence directory.
  mkdir -m 700 -- "$UDFORA_CHECK_LOGS"
  logs=$(cd "$UDFORA_CHECK_LOGS" && pwd)
else
  logs=$(mktemp -d)
  trap 'rm -rf -- "$logs"' EXIT
fi
names=()
pids=()

start() {
  local name=$1
  shift
  names+=("$name")
  "$@" >"$logs/${#pids[@]}" 2>&1 &
  pids+=("$!")
}

shell_scripts() {
  local script
  while IFS= read -r script; do
    case $(head -n 1 "$script") in
      *bash*) bash -n "$script" ;;
      *) sh -n "$script" ;;
    esac
  done < <(find scripts packaging -name '*.sh')
  command -v shellcheck >/dev/null || return 1
  find scripts packaging -name '*.sh' -exec shellcheck {} + || return 1
  scripts/check-package-privacy.sh || return 1
  if [[ $OSTYPE == linux* ]]; then scripts/test-distribution.sh; fi
}

workflows() {
  actionlint .github/workflows/*.yml
}

compile_chain() {
  local failed=0
  cargo clippy --workspace --all-targets --all-features --locked "$@" -- -D warnings || failed=1
  cargo test --workspace --all-features --no-fail-fast --locked "$@" || failed=1
  cargo test --locked -p udfora-cli --example third_party_notices || failed=1
  cargo check --workspace --all-targets --locked --no-default-features || failed=1
  cargo test --locked --no-default-features -p udfora-convert --test phase03_media heif || failed=1
  cargo test --locked --no-default-features -p udfora-cli -p udfora-platform || failed=1
  cargo build --locked -p udfora-cli -p udfora-desktop || failed=1
  cargo run --quiet --locked -p udfora-cli -- --version || failed=1
  return "$failed"
}

start "format" cargo fmt --all -- --check
start "shell scripts" shell_scripts
start "workflow files" workflows
start "licenses and advisories" cargo deny --locked --all-features check
start "clippy, tests, start-up" compile_chain "$@"

failed=0
for index in "${!pids[@]}"; do
  status=0
  wait "${pids[$index]}" || status=$?
  printf '%s\t%s\t%s\n' "$index" "$status" "${names[$index]}" >> "$logs/results.tsv"
  case $status in
    0)
      echo "passed   ${names[$index]}"
      awk '/^test result:/{n+=$4; f+=$6; i+=$8} END{if(n)printf "         %d test executions, %d failed, %d ignored\n", n,f,i}' "$logs/$index"
      ;;
    *)
      echo "FAILED   ${names[$index]}"
      sed 's/^/    /' "$logs/$index"
      failed=1
      ;;
  esac
done
exit "$failed"
