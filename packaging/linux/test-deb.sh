#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Exercise dpkg without a host transaction or access to a real home directory.
set -euo pipefail
umask 077
[[ $# == 1 && -d $1 && $EUID -ne 0 ]] || {
    echo 'Usage / Kullanım  packaging/linux/test-deb.sh PACKAGE_DIRECTORY' >&2
    exit 2
}
debs=("$1"/udfora_*.deb)
deb=${debs[0]}
[[ ${#debs[@]} == 1 && $(dpkg-deb -f "$deb" Package) == udfora ]]
work=$(mktemp -d "${TMPDIR:-/tmp}/udfora-dpkg.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
dpkg-deb --control "$deb" "$work/control"
[[ -z $(find "$work/control" -mindepth 1 ! -name control ! -name md5sums -print -quit) ]]
# Report real installed dependency versions to the private dpkg database.
mkdir -p "$work/root/var/lib/dpkg/info"
dpkg-deb -f "$deb" Depends | tr ',' '\n' | awk '{print $1}' |
    xargs dpkg-query -W -f="Package: \${Package}\nStatus: \${Status}\nVersion: \${Version}\nArchitecture: \${Architecture}\nMaintainer: \${Maintainer}\nDescription: Local dependency\n\n" \
    > "$work/root/var/lib/dpkg/status"
while read -r name; do
    touch "$work/root/var/lib/dpkg/info/$name.list"
done < <(awk '/^Package:/ {print $2}' "$work/root/var/lib/dpkg/status")
# UID 0 exists only inside this fresh user namespace, mapped to the unprivileged caller.
bwrap --unshare-all --uid 0 --gid 0 --new-session --die-with-parent --clearenv \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/sbin /sbin \
    --symlink usr/lib /lib --symlink usr/lib64 /lib64 --ro-bind /etc/ld.so.cache /etc/ld.so.cache \
    --dev /dev --proc /proc --tmpfs /tmp --tmpfs /var --ro-bind "$deb" /udfora.deb \
    --bind "$work" /work --chdir /work --setenv HOME /work/profile \
    --setenv PATH /usr/bin:/usr/sbin --setenv LANG C.UTF-8 \
    /bin/bash -eu <<'LAB'
package() { dpkg --root=/work/root "$@"; }
package --install /udfora.deb
test -x root/usr/bin/udfora-desktop
root/usr/bin/udfora --lang en menu install >/dev/null
test -x "$HOME/.config/caja/scripts/Convert to UDF"
package --install /udfora.deb
printf '120.03 mg\n' > '/work/Örnek 1.txt'
"$HOME/.local/share/nautilus/scripts/Convert to UDF" '/work/Örnek 1.txt' >/dev/null 2>&1
root/usr/bin/udfora validate '/work/Örnek 1.udf' >/dev/null
root/usr/bin/udfora --lang en menu uninstall >/dev/null
test -z "$(find "$HOME" -type f -print -quit)"
package --purge udfora
test ! -e root/usr/bin/udfora
test ! -e root/usr/share/applications/udfora.desktop
test ! -e root/usr/share/mime/packages/udfora-udf.xml
test -s '/work/Örnek 1.udf'
printf '%s\n' 'Isolated dpkg install, reinstall, user menu cycle and purge passed.'
LAB
