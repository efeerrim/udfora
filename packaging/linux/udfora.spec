# SPDX-License-Identifier: GPL-3.0-or-later
# Unsigned application RPM, assembled from the verified offline staging tree.
# The separate corresponding source archive includes these packaging scripts.
%global debug_package %{nil}
# Cargo already produced the final binaries. Keep the same bytes across
# DEB, tar and RPM. Other checks (including RPATH and ELF requires) still run.
%global __brp_strip %{nil}
%global __brp_strip_comment_note %{nil}
%global _binary_payload w6.zstdio
%global _build_id_links none
%global _buildhost udfora.invalid
%global use_source_date_epoch_as_buildtime 1
%global clamp_mtime_to_source_date_epoch 1

Name:           udfora
Version:        %{udfora_version}
Release:        1
Summary:        Offline UYAP document converter
License:        GPL-3.0-or-later
Source0:        usr.tar
ExclusiveArch:  x86_64 aarch64
# Iced dynamically loads both window systems. ELF auto-requires stay enabled.
Requires:       fontconfig, libgcc, libxkbcommon, libxkbcommon-x11, libwayland-client
Requires:       libX11, libXcursor, libXi, libXrandr
Requires:       hicolor-icon-theme, xdg-utils, shared-mime-info, libnotify

# xdg-open on Plasma uses kde-open. KDialog provides a fallback when a
# minimal desktop has no notification service. Other desktops stay independent.
Recommends:     (kde-cli-tools if dolphin)
Recommends:     (kdialog if dolphin)

%description
Convert local documents to UDF with a native window or the command line.
Enable file manager commands in Settings for each account.
This private test build does not include HEIC decoding.

%install
install -d "%{buildroot}"
tar -xf "%{SOURCE0}" -C "%{buildroot}"

%files
%{_bindir}/udfora
%{_bindir}/udfora-desktop
%{_datadir}/applications/udfora.desktop
%{_datadir}/icons/hicolor/512x512/apps/udfora.png
%{_datadir}/icons/hicolor/scalable/apps/udfora.svg
%{_datadir}/mime/packages/udfora-udf.xml
# Keep the entire linked notice tree even on installations without documentation.
%license %{_datadir}/doc/udfora
