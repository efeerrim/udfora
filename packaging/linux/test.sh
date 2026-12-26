#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Use only a locally built, trusted directory. Never run as root or reach a login session.
set -euo pipefail
umask 077
[[ $# == 1 && -d $1 && $EUID -ne 0 ]] || {
    echo 'Usage / Kullanım  packaging/linux/test.sh PACKAGE_DIRECTORY' >&2
    exit 2
}
out=$(cd "$1" && pwd -P)
(cd "$out" && sha256sum --check SHA256SUMS)
root=$(mktemp -d "${TMPDIR:-/tmp}/udfora-linux.XXXXXXXX")
trap 'rm -rf -- "$root"' EXIT
export HOME="$root/Örnek %F ' \"hesap\""
export XDG_DATA_HOME="$HOME/data" XDG_CONFIG_HOME="$HOME/config" XDG_STATE_HOME="$HOME/state"
export XDG_RUNTIME_DIR="$root/runtime" XDG_CACHE_HOME="$root/cache"
export LANG=C.UTF-8 LC_ALL=C.UTF-8
unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS XDG_CURRENT_DESKTOP
mkdir -p -- "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME/Thunar" "$XDG_DATA_HOME/nautilus/scripts"
printf '%s\n' '<actions><!-- Custom --></actions>' > "$XDG_CONFIG_HOME/Thunar/uca.xml"
printf '%s\n' '# Own script mentioning Udfora' > "$XDG_DATA_HOME/nautilus/scripts/Other"
sha256sum -- "$XDG_CONFIG_HOME/Thunar/uca.xml" "$XDG_DATA_HOME/nautilus/scripts/Other" > "$root/foreign"

(umask 022; tar -xzf "$out"/udfora-*-linux-*.tar.gz --no-same-owner -C "$root")
packages=("$root"/udfora-*-linux-*)
archive=${packages[0]}
check_notices() {
    # A private staging directory can mask unreadable system licenses when
    # tests run as the package builder. Verify modes, not just readability.
    local wrong
    wrong=$(find "$1" ! \( -type f -perm 0644 -o -type d -perm 0755 \) -print -quit)
    if [[ -n $wrong ]]; then
        echo 'Invalid notice permissions / Lisans dosyası izinleri geçersiz' >&2
        return 1
    fi
}
check_notices "$archive/licenses"
app="$XDG_DATA_HOME/udfora/portable"
launcher="$XDG_DATA_HOME/applications/udfora.desktop"
mime="$XDG_DATA_HOME/mime/packages/udfora-udf.xml"
script="$XDG_DATA_HOME/nautilus/scripts/Convert to UDF"
caja="$XDG_CONFIG_HOME/caja/scripts/Convert to UDF"
menus=("$script" "$script and Open" "$caja" "$caja and Open"
       "$XDG_DATA_HOME/kio/servicemenus/udfora.desktop"
       "$XDG_DATA_HOME/nemo/actions/udfora-convert"{,-open}.nemo_action
       "$XDG_DATA_HOME/Thunar/sendto/udfora-convert"{,-open}.desktop)
# An existing Caja script must abort registration in both XDG roots.
mkdir -p -- "${caja%/*}"
printf 'custom\n' > "$caja"
if "$archive/install.sh" >"$root/conflict" 2>&1; then exit 1; fi
[[ ! -e $app && ! -e $mime && ! -e $launcher && ! -e $script && $(<"$caja") == custom ]]
mv -- "$caja" "$root/kept"
"$archive/install.sh"
for entry in "${menus[@]}"; do [[ -s $entry ]]; done
[[ -x $script && -x $caja && -x $app/bin/udfora-desktop && -s $mime ]]
desktop-file-validate "$launcher" "$XDG_DATA_HOME"/Thunar/sendto/udfora*.desktop
grep -q '^Exec=/usr/bin/env -C ".*%%F' "$launcher"
if grep -q '^MimeType=' "$launcher"; then exit 1; fi
[[ ! -e "$XDG_CONFIG_HOME/mimeapps.list" ]]
if command -v gio >/dev/null; then
    # Check that GLib resolves the escaped executable path without opening a GUI.
    sed 's|\./udfora-desktop$|./udfora --version|' "$launcher" > "$root/probe.desktop"
    [[ $(GIO_USE_VFS=local gio launch "$root/probe.desktop") == "udfora "* ]]
    # env -C changes the working directory. Real %F expansion must still supply
    # absolute names, preserve an existing sibling and convert the next item.
    first="$root/A %F"
    second="$root/B #iş"
    printf 'first\n' > "$first.txt"
    printf 'second\n' > "$second.txt"
    printf 'keep\n' > "$first.udf"
    sha256sum -- "$first.txt" "$second.txt" "$first.udf" > "$root/originals"
    GIO_USE_VFS=local gio launch "$XDG_DATA_HOME/Thunar/sendto/udfora-convert.desktop" \
        "$first.txt" "$second.txt" >"$root/selection" 2>&1
    for _ in {1..100}; do if [[ -s $second.udf ]]; then break; fi; sleep .1; done
    "$app/bin/udfora" validate "$second.udf" >/dev/null
    sha256sum --check --status "$root/originals"
fi
"$archive/install.sh"
sha256sum --check --status "$root/foreign"
a="$root/-Ölçü %F.txt"
b="$root/Rapor '2'.txt"
printf '0.125 mg\n' > "$a"
printf '2.98 mg\n' > "$b"
sha256sum -- "$a" "$b" > "$root/source"
"$script" "$a" "$b" >"$root/output" 2>&1
for f in "${a%.txt}.udf" "${b%.txt}.udf"; do
    "$app/bin/udfora" validate "$f" >/dev/null
    [[ $(xdg-mime query filetype "$f") == application/udf ]]
    sha256sum -- "$f" >> "$root/source"
done
if "$caja" "$a" "$b" >"$root/again" 2>&1; then exit 1; fi
sha256sum --check --status "$root/source"
printf 'custom\n' > "$app/other"
if "$archive/uninstall.sh" >"$root/conflict" 2>&1; then exit 1; fi
[[ $(<"$app/other") == custom ]]
mv "$app/other" "$root/other"
"$app/uninstall.sh"
"$archive/uninstall.sh"
for item in "$mime" "$launcher" "$app" "${menus[@]}" \
    "$XDG_DATA_HOME/icons/hicolor/scalable/apps/udfora.svg" \
    "$XDG_DATA_HOME/icons/hicolor/512x512/apps/udfora.png"; do [[ ! -e $item ]]; done
sha256sum --check --status "$root/foreign"
sha256sum --check --status "$root/source"
printf '%s\n' 'Portable installation, update, conversion, conflict and removal checks passed.'

check_tree() (
    cd "$1"
    [[ -s usr/share/doc/udfora/dependencies/packages.tsv && -s usr/share/doc/udfora/LICENSE &&
       -s usr/share/mime/packages/udfora-udf.xml && -x usr/bin/udfora-desktop ]]
    for file in udfora udfora-desktop; do cmp "usr/bin/$file" "$archive/bin/$file"; done
    cmp usr/share/doc/udfora/LICENSES/third-party/ASSESSMENT.tsv "$archive/licenses/LICENSES/third-party/ASSESSMENT.tsv"
    check_notices usr/share/doc/udfora
    desktop-file-validate usr/share/applications/udfora.desktop
    usr/bin/udfora --version
)
shopt -s nullglob
deb=("$out"/udfora_*.deb)
rpms=("$out"/udfora-*.rpm)
(( ${#deb[@]} + ${#rpms[@]} > 0 && ${#deb[@]} <= 1 && ${#rpms[@]} <= 1 ))
if (( ${#deb[@]} )); then
    (umask 022; dpkg-deb -R "${deb[0]}" "$root/deb")
    [[ $(dpkg-deb -f "${deb[0]}" Package) == udfora ]]
    # Inspect the archived payload, independently of the packaging filesystem.
    # The package only ships regular files and directories.
    expected=$(dpkg-deb --fsys-tarfile "${deb[0]}" | tar --numeric-owner -tvf - |
        awk '/^-/ { kib += int(($3 + 1023) / 1024); next }
             /^d/ { kib++; next }
             { exit 1 }
             END { print kib }')
    declared=$(dpkg-deb -f "${deb[0]}" Installed-Size)
    if [[ $declared != "$expected" ]]; then
        printf 'Installed-Size %s KiB, expected / beklenen %s KiB\n' "$declared" "$expected" >&2
        exit 1
    fi
    (cd "$root/deb" && md5sum --check --status DEBIAN/md5sums)
    for script in preinst postinst prerm postrm; do [[ ! -e $root/deb/DEBIAN/$script ]]; done
    check_tree "$root/deb"
    printf '%s\n' 'DEB metadata and extracted payload verified. No system installation.'
fi
if (( ${#rpms[@]} )); then
    rpm_file=${rpms[0]}
    [[ $(rpm -qp --qf '%{NAME} %{ARCH} %{LICENSE}' "$rpm_file") == "udfora $(uname -m) GPL-3.0-or-later" ]]
    scripts=$(rpm -qp --scripts --triggers "$rpm_file")
    [[ -z $scripts ]]
    rpm -qpR "$rpm_file" > "$root/requires"
    grep -q '^libc.so.6(GLIBC_' "$root/requires"
    grep -qx libxkbcommon-x11 "$root/requires"
    mkdir "$root/rpm"
    (umask 022; cd "$root/rpm" && rpm2cpio "$rpm_file" | cpio --quiet --no-absolute-filenames -id)
    check_tree "$root/rpm"
    printf '%s\n' 'RPM metadata and extracted payload verified. No system installation.'
fi
