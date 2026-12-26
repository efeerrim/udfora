#!/bin/sh
# Install the current user's file-manager actions.
# Usage: install-context-menus.sh [path-to-udfora]
#
# UDFORA_LOCALE (tr or en) overrides the user's language.
# The udfora program writes the files itself, so quoting rules exist in one place only.
set -eu

bin=${1:-$(command -v udfora || true)}
if [ -z "$bin" ] && [ -x "$HOME/.local/bin/udfora" ]; then
  bin=$HOME/.local/bin/udfora
fi
if [ -z "$bin" ] || [ ! -x "$bin" ]; then
  echo "udfora bulunamadı. Yolunu verin: install-context-menus.sh /yol/udfora" >&2
  echo "udfora was not found. Pass its path: install-context-menus.sh /path/to/udfora" >&2
  exit 1
fi

# A name starting with "-" or without a folder must not be taken for an option or searched in PATH.
case $bin in
  */*) ;;
  *) bin=./$bin ;;
esac
if [ -n "${UDFORA_LOCALE:-}" ]; then
  exec "$bin" menu install --lang "$UDFORA_LOCALE" --program "$bin"
fi
exec "$bin" menu install --program "$bin"
