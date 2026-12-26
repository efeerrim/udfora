#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Optional admin helper. Desktop Settings uses the same guarded logic.
set -eu

bin=${1:-/Applications/Udfora.app/Contents/MacOS/udfora}
if [ "$#" -eq 0 ] && [ -x "$HOME/Applications/Udfora.app/Contents/MacOS/udfora" ]; then
  bin=$HOME/Applications/Udfora.app/Contents/MacOS/udfora
fi
if [ ! -f "$bin" ] || [ ! -x "$bin" ]; then
  echo "Udfora bulunamadı. Önce uygulamayı yükleyin. / Install Udfora first." >&2
  exit 1
fi
case $bin in
  /*) ;;
  *) bin=$PWD/$bin ;;
esac
"$bin" --lang "${UDFORA_LOCALE:-tr}" menu uninstall
# macOS can also discover Services at the next login.
if [ -x /System/Library/CoreServices/pbs ]; then
  /System/Library/CoreServices/pbs -update 2>/dev/null || true
fi
