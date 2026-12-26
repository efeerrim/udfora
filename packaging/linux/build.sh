#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build unsigned local packages on the target Linux architecture. Never install on the host.
set -euo pipefail
export LC_ALL=C SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-1767225600}
umask 022
fail() { printf '%s\n' "$*" >&2; exit 1; }
[[ $# == 1 && -n $1 ]] || fail 'Usage / Kullanım  packaging/linux/build.sh NEW_DIRECTORY'
formats=${UDFORA_LINUX_PACKAGES:-}
if [[ -z $formats ]]; then
    if command -v dpkg-deb >/dev/null; then formats=deb; else formats=rpm; fi
fi
case "$formats" in
    deb|rpm|both) ;;
    *) fail 'UDFORA_LINUX_PACKAGES = deb | rpm | both' ;;
esac
mkdir -- "$1"
out=$(cd "$1" && pwd -P)
cd "$(dirname "$0")/../.."
work=$(mktemp -d "$out/.stage.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
version=$(scripts/package-version.sh)
linux_version=$(scripts/package-version.sh linux)

if [[ -n ${UDFORA_BIN_DIR:-} ]]; then
    bin=$UDFORA_BIN_DIR
else
    scripts/package-rust.sh build --offline --locked --release --no-default-features -p udfora-cli -p udfora-desktop -j2
    bin=${CARGO_TARGET_DIR:-target}/release
fi
arch_for() {
    local machine
    machine=$(readelf -h "$1" | awk -F: '/Machine:/ {print $2}')
    case $machine in
        *X86-64*) echo amd64 ;;
        *AArch64*) echo arm64 ;;
        *) fail 'Unsupported architecture / Mimari desteklenmiyor' ;;
    esac
}
scripts/package-rust.sh verify "$bin/udfora" "$bin/udfora-desktop"
scripts/package-version.sh check "$bin/udfora" "$bin/udfora-desktop"
arch=$(arch_for "$bin/udfora")
runner=()
if [[ $arch != "$(arch_for "/proc/$$/exe")" ]]; then
    [[ ${UDFORA_RUNNER:-} == /* && -f $UDFORA_RUNNER && -x $UDFORA_RUNNER ]] ||
        fail 'Set UDFORA_RUNNER to the absolute emulator path / UDFORA_RUNNER için emülatörün tam yolunu belirtin'
    runner=("$UDFORA_RUNNER")
fi
[[ $arch == "$(arch_for "$bin/udfora-desktop")" && -x "$bin/udfora-desktop" &&
   $("${runner[@]}" "$bin/udfora" --version) == "udfora $version" ]] || fail 'Binary mismatch / Çalıştırılabilir dosyalar uyuşmuyor'
"${runner[@]}" "$bin/udfora" --json formats | jq -e 'any(.not_supported[].extensions[]; . == "heic")' >/dev/null ||
    fail 'Rebuild without HEIC / HEIC özelliğini kapatarak yeniden derleyin'
notices=${UDFORA_NOTICES_DIR:-"$work/notices"}
if [[ -z ${UDFORA_NOTICES_DIR:-} ]]; then scripts/package-notices.sh "$notices"; fi
for file in LICENSE LICENSES/Apache-2.0.txt NOTICE THIRD-PARTY-NOTICES.md docs/LICENSING.md \
            docs/DEPENDENCIES.md docs/LOCAL-RENDERING.md dependencies/{packages,files,REVIEW}.tsv; do
    [[ -s "$notices/$file" ]] || fail "Missing notice / Lisans bildirimi eksik  $file"
done
[[ -z $(find "$notices" ! -type d ! -type f -print -quit) && -d "$notices/dependencies/texts" ]] ||
    fail 'Invalid notices tree / Lisans dizini geçersiz'
for file in LICENSE LICENSES/third-party/ASSESSMENT.tsv NOTICE THIRD-PARTY-NOTICES.md; do cmp "$file" "$notices/$file"; done

name="udfora-$version-linux-$arch"
portable="$work/$name"
mkdir -p "$portable"/{bin,share}
install -m 755 "$bin"/{udfora,udfora-desktop} "$portable/bin/"
install -m 755 packaging/linux/{install,uninstall}.sh "$portable/"
install -m 644 packaging/assets/udfora.{png,svg} packaging/linux/{udfora.desktop,udfora-udf.xml} "$portable/share/"
install -m 644 docs/LINUX.md "$portable/"
cp -R "$notices" "$portable/licenses"
# An external staging directory may have been prepared with umask 077.
# Change only the packaged copies. System users need to read these notices.
find "$portable/licenses" -type d -exec chmod 0755 {} +
find "$portable/licenses" -type f -exec chmod 0644 {} +
printf '%s\n' 'Udfora portable v1' > "$portable/.udfora-package"
desktop-file-validate "$portable/share/udfora.desktop"
glibc=$(readelf --version-info "$portable"/bin/* |
    sed -n 's/.*Name: GLIBC_\([0-9][0-9.]*\).*/\1/p' | sort -V | tail -n 1)
[[ -n $glibc ]] || fail 'Unknown glibc ABI / glibc sürümü belirlenemedi'
printf 'version=%s\narchitecture=%s\nglibc_min=%s\nlicense=GPL-3.0-or-later\n' "$version" "$arch" "$glibc" > "$portable/package.txt"
(
    cd "$portable"
    find . -type f ! -path ./SHA256SUMS -print0 | sort -z | xargs -0 sha256sum -- > SHA256SUMS
)

deb="$work/deb"
share="$deb/usr/share"
mkdir -p "$deb"/{DEBIAN,usr/bin} "$share/doc/udfora"
install -m 755 "$portable"/bin/* "$deb/usr/bin/"
install -Dm 644 "$portable/share/udfora.desktop" "$share/applications/udfora.desktop"
install -Dm 644 "$portable/share/udfora-udf.xml" "$share/mime/packages/udfora-udf.xml"
install -Dm 644 "$portable/share/udfora.svg" "$share/icons/hicolor/scalable/apps/udfora.svg"
install -Dm 644 "$portable/share/udfora.png" "$share/icons/hicolor/512x512/apps/udfora.png"
cp -R "$portable/licenses/." "$share/doc/udfora/"
install -m 644 "$portable"/{LINUX.md,package.txt} "$share/doc/udfora/"
install -m 644 NOTICE "$share/doc/udfora/copyright"
# Debian Policy 5.6.20. Count the payload in KiB, independent of block
# allocation on the staging disk. Exclude the control data and count links once.
installed_size=$(
    cd "$deb"
    find . -path ./DEBIAN -prune -o -printf '%y %D:%i %s\n' |
        awk '$1 == "f" || $1 == "l" {
                 if (!seen[$2]++) kib += int(($3 + 1023) / 1024)
                 next
             }
             { kib++ }
             END { print kib }'
)
# No maintainer scripts. Only dpkg-owned paths and distribution MIME/icon triggers.
cat > "$deb/DEBIAN/control" <<CONTROL
Package: udfora
Version: $linux_version
Architecture: $arch
Section: utils
Priority: optional
Maintainer: Efe <udfora@localhost.invalid>
Installed-Size: $installed_size
Depends: libc6 (>= $glibc), libgcc-s1, libfontconfig1, libxkbcommon0, libwayland-client0, libx11-6, libxcursor1, libxi6, libxrandr2, libxkbcommon-x11-0, xdg-utils, shared-mime-info, hicolor-icon-theme, libnotify-bin
Description: Offline UYAP document converter
 Convert local documents to UDF using Udfora's native window or CLI.
 Enable file manager commands in Settings for each account.
CONTROL
(
    cd "$deb"
    find usr -type f -print0 | sort -z | xargs -0 md5sum -- > DEBIAN/md5sums
)
pkg="udfora_${linux_version}_$arch.deb"
packages=("$name.tar.gz")
if [[ $formats != rpm ]]; then
    dpkg-deb --build --root-owner-group --threads-max=2 -Zxz -z4 "$deb" "$work/$pkg"
    packages+=("$pkg")
fi
if [[ $formats != deb ]]; then
    # Keep paths supplied by the user out of RPM macros and generated shell code.
    case "$arch" in amd64) cpu=x86_64 ;; arm64) cpu=aarch64 ;; esac
    top=$(mktemp -d /tmp/udfora-rpm.XXXXXXXX)
    trap 'rm -rf -- "$top" "$work"' EXIT
    mkdir -p "$top"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS}
    tar --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
        -C "$deb" -cf "$top/SOURCES/usr.tar" usr
    rpmbuild -bb --target "$cpu" --define "_topdir $top" --define "udfora_version $linux_version" \
        packaging/linux/udfora.spec
    package="udfora-$linux_version-1.$cpu.rpm"
    file="$top/RPMS/$cpu/$package"
    metadata=$(rpm -qp --qf '%{ARCH}' "$file")
    scripts=$(rpm -qp --scripts --triggers "$file")
    [[ $metadata == "$cpu" && -z $scripts ]] ||
        fail 'Unexpected RPM metadata / RPM üstverisi beklenenden farklı'
    # Some builders strip the staged binaries. Compare every file digest, including all notices.
    (cd "$deb" && find usr -type f -print0 | xargs -0 sha256sum -- | sort) > "$top/staged"
    rpm -qp --qf '[%{FILEDIGESTS}  %{FILENAMES}\n]' "$file" |
        sed -n 's|^\([0-9a-f]\{64\}\)  /usr/|\1  usr/|p' | sort > "$top/packaged"
    cmp "$top/staged" "$top/packaged"
    cp "$file" "$work/"
    packages+=("$package")
fi
tar --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
    -C "$work" -cf - "$name" | gzip -n > "$work/$name.tar.gz"
for file in "${packages[@]}"; do mv -- "$work/$file" "$out/"; done
(cd "$out"; sha256sum -- "${packages[@]}" > SHA256SUMS)
printf 'Unsigned, local testing only / İmzasız, yalnız yerel test için\n'
