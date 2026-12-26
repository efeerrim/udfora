#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Prefer the matching binary's list. The fallback handles a deleted portable directory.
set -eu
bin=${1:-$(command -v udfora || true)}
if [ -n "$bin" ] && [ -x "$bin" ]; then
  case $bin in */*) ;; *) bin=./$bin ;; esac
  exec "$bin" menu uninstall
fi

case ${XDG_DATA_HOME:-} in
  /*) data=$XDG_DATA_HOME ;;
  *) data=$HOME/.local/share ;;
esac
case ${XDG_CONFIG_HOME:-} in
  /*) config=$XDG_CONFIG_HOME ;;
  *) config=$HOME/.config ;;
esac

remove() {
  base=$1 dir=$2 sub=$3 name=$4 marker=$5
  file=$base/$dir/$sub/$name
  if [ -L "$base/$dir" ] || [ -L "$base/$dir/$sub" ] || [ -L "$file" ] || [ ! -f "$file" ]; then
    return 0
  fi
  if grep -Fqx -- "$marker" "$file" && grep -Fq -- ' convert --mode auto --lang ' "$file" &&
      grep -Fq -- ' --notify -- ' "$file"; then
    rm -f -- "$file"
    # Leave shared file-manager directories and their watches intact.
  fi
}
remove "$data" kio servicemenus udfora.desktop "X-KDE-Submenu=Udfora"
for stem in udfora-convert udfora-convert-open; do
  remove "$data" Thunar sendto "$stem.desktop" "X-Udfora-Action=true"
done
for name in "Convert to UDF" "Convert to UDF and Open" "UDF'ye dönüştür" "UDF'ye dönüştür ve aç"; do
  remove "$data" nautilus scripts "$name" '# Installed by "udfora menu install".'
  remove "$config" caja scripts "$name" '# Installed by "udfora menu install".'
done
for stem in udfora-convert udfora-convert-open; do
  remove "$data" nemo actions "$stem.nemo_action" "Comment=Convert on this computer to the UYAP UDF format with Udfora"
done
echo "Udfora menü kayıtları kontrol edildi / Udfora menu entries checked."
