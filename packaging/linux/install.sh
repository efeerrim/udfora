#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The portable archive owns one private payload and four desktop files.
set -euo pipefail
umask 077
bundle=$(cd "$(dirname "$0")" && pwd -P)
action=${1:-install}
[[ $# -le 1 && ( $action == install || $action == uninstall ) ]] || exit 2
case ${LC_ALL:-${LC_MESSAGES:-${LANG:-}}} in tr*) language='tr' ;; *) language='en' ;; esac

message() {
    local msg=$1
    if [[ $language == tr ]]; then msg=$2; fi
    printf '%s\n' "$msg" >&2
    if [[ -n ${DBUS_SESSION_BUS_ADDRESS:-} && ! -t 2 ]]; then
        timeout 4 notify-send -- Udfora "$msg" 2>/dev/null ||
            timeout 18 zenity --info --no-markup --title=Udfora --timeout=15 --text="$msg" 2>/dev/null || :
    fi
}
fail() { message "$@"; exit 1; }
conflict() {
    fail 'Existing files differ. Keep them safe and check the previous installation.' \
         'Mevcut dosyalar farklı. Dosyaları koruyun ve önceki kurulumu kontrol edin.'
}

[[ $EUID -ne 0 && $HOME == /* ]] ||
    fail 'Run as a regular user.' 'Normal kullanıcı olarak çalıştırın.'
command -v update-mime-database >/dev/null ||
    fail 'Install shared-mime-info using your software manager.' \
         'Yazılım yöneticinizden shared-mime-info paketini kurun.'
case ${XDG_DATA_HOME:-} in /*) data=$XDG_DATA_HOME ;; *) data=$HOME/.local/share ;; esac
[[ $data != / && ! $data =~ [[:cntrl:]] ]] || conflict
if [[ $action == uninstall && ! -d $data ]]; then exit 0; fi
mkdir -p -- "$data"
data=$(cd "$data" && pwd -P)
[[ $data != / && ! $data =~ [[:cntrl:]] ]] || conflict
app="$data/udfora/portable"
paths=("$app" "$data/applications/udfora.desktop" "$data/icons/hicolor/scalable/apps/udfora.svg"
       "$data/icons/hicolor/512x512/apps/udfora.png" "$data/mime/packages/udfora-udf.xml")
for path in "${paths[@]}"; do
    while [[ $path != "$data" ]]; do
        [[ ! -L $path ]] || conflict
        path=${path%/*}
    done
done
if [[ $action == uninstall && ! -e $app ]]; then exit 0; fi

# Recompute the manifest from this directory. Never follow names from a checksum file.
verify() (
    cd "$1" || exit 1
    [[ -z $(find . ! -type d ! -type f -print -quit) && -x bin/udfora && -x bin/udfora-desktop &&
       -f SHA256SUMS && -f .udfora-package && $(<.udfora-package) == 'Udfora portable v1' ]] || exit 1
    find . -type f ! -path ./SHA256SUMS -print0 | LC_ALL=C sort -z | xargs -0 sha256sum -- | cmp -s SHA256SUMS -
)
if [[ -e $app ]]; then verify "$app" || conflict; fi
if [[ $action == install ]]; then
    verify "$bundle" || fail 'The package is incomplete or modified.' 'Paket eksik veya değiştirilmiş.'
    "$bundle/bin/udfora" --version >/dev/null ||
        fail 'Check the CPU architecture and glibc version.' 'İşlemci mimarisini ve glibc sürümünü kontrol edin.'
fi

# Desktop Entry key-file unescaping precedes Exec argument parsing.
desktop_files() {
    local src=$1 dest=$2 program
    program=$(printf '%s' "$app/bin/udfora-desktop" | sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')
    mkdir -- "$dest"
    grep -v '^Exec=' "$src/share/udfora.desktop" > "$dest/1"
    if [[ $program == *%* ]]; then
        # GIO tests the first executable before it expands %% to a literal percent.
        printf 'Exec=/usr/bin/env -C "%s" ./udfora-desktop\n' "${program%/*}" >> "$dest/1"
    else
        printf 'Exec="%s"\n' "$program" >> "$dest/1"
    fi
    cp -- "$src/share/udfora.svg" "$dest/2"
    cp -- "$src/share/udfora.png" "$dest/3"
    cp -- "$src/share/udfora-udf.xml" "$dest/4"
}

# Stage on the same filesystem. Restore the prior installation if registration fails.
work=$(mktemp -d "$data/.udfora.XXXXXXXX")
changed=()
finish() {
    local status=$? i
    if ((status != 0)); then
        for i in "${changed[@]}"; do
            if [[ -e "${paths[i]}" ]]; then mv -T -- "${paths[i]}" "$work/failed-$i"; fi
            if [[ -e "$work/old-$i" ]]; then mv -T -- "$work/old-$i" "${paths[i]}"; fi
        done
        if ((${#changed[@]})); then update-mime-database "$data/mime" >/dev/null 2>&1 || :; fi
        if ((${#changed[@]})); then
            message 'Setup stopped. Check storage, file permissions and menu conflicts.' \
                    'Kurulum durdu. Boş alanı, izinleri ve menü çakışmalarını kontrol edin.'
        fi
    fi
    rm -rf -- "$work"
}
trap finish EXIT
trap 'exit 1' HUP INT TERM
if [[ -d $app ]]; then desktop_files "$app" "$work/current"; fi
for i in 1 2 3 4; do
    if [[ -e "${paths[i]}" ]]; then
        [[ -f "${paths[i]}" ]] || conflict
        cmp -s "${paths[i]}" "$work/current/$i" || conflict
    fi
done
if [[ $action == install ]]; then
    desktop_files "$bundle" "$work/new"
    cp -R -- "$bundle" "$work/new/0"
    verify "$work/new/0" || conflict
fi
for i in "${!paths[@]}"; do
    path=${paths[i]}
    if [[ -e $path ]]; then mv -T -- "$path" "$work/old-$i"; fi
    changed+=("$i")
    if [[ $action == install ]]; then
        mkdir -p -- "${path%/*}"
        mv -T -- "$work/new/$i" "$path"
    fi
done
if [[ -d $data/mime ]]; then update-mime-database "$data/mime"; fi
if [[ $action == install ]]; then
    "$app/bin/udfora" --lang "$language" menu install >/dev/null
    message 'Udfora installed. Right-click a document to convert it.' \
            'Udfora kuruldu. Dönüştürmek için belgeye sağ tıklayın.'
else
    "$work/old-0/bin/udfora" --lang "$language" menu uninstall >/dev/null
    rmdir -- "$data/udfora" 2>/dev/null || :
    message 'Udfora removed. Your documents are unchanged.' \
            'Udfora kaldırıldı. Belgeleriniz değişmedi.'
fi
