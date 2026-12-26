#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the common local testing package's license directory. Preserve the audit findings.
set -euo pipefail
[[ $# == 1 && -n $1 && ! -e $1 ]] || { echo 'Usage: scripts/package-notices.sh NEW_DIRECTORY' >&2; exit 2; }
mkdir -- "$1"
out=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
cp -R LICENSE LICENSES NOTICE THIRD-PARTY-NOTICES.md "$out/"
mkdir "$out/docs"
for file in LICENSING DEPENDENCIES LOCAL-RENDERING; do cp "docs/$file.md" "$out/docs/"; done
scripts/third-party-notices.sh "$out/dependencies"
( cd "$out"; find . -type d -exec chmod 755 {} +; find . -type f -exec chmod 644 {} + )
