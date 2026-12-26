# Linux üzerinde Udfora · Udfora on Linux

## Türkçe

[Beta paketleri](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.2) imzasızdır. ARM64 kurulumu ve sağ tık menüsü henüz fiziksel cihazda doğrulanmadı. [Pardus 25 kurulumu](USAGE-TR.md#pardus-25) için aynı DEB paketini kullanın. Aynı kullanıcı için tek kurulum yöntemi seçin. Dosya yöneticisindeki komutlar Udfora kapalıyken de çalışır.

### Kullanıcı kurulumu

1. İşlemcinize uygun `.tar.gz` arşivini ayrı bir klasöre çıkarın. Paketteki `package.txt` dosyası işlemci mimarisini ve gereken en düşük glibc sürümünü gösterir.
2. Klasördeki `install.sh` dosyasını normal kullanıcı olarak çalıştırın. Dosya yöneticiniz betikleri doğrudan çalıştırmıyorsa dosyanın özelliklerinden çalıştırma iznini kontrol edin ve **Program olarak çalıştır** seçeneğini kullanın. Varsayılan veri dizini `~/.local/share` altındadır. Uygulama `udfora/portable` altına kopyalanır. Sağ tık komutları eklenir.
3. Uygulamalar menüsünden Udfora'yı açın. Ayarlar'da yerel bileşenlerin durumunu kontrol edin. İlk deneme için örnek bir TXT belgesine sağ tıklayıp **UDF'ye dönüştür** komutunu seçin. Kaynakla aynı klasördeki UDF'yi inceleyin.
4. Yeni bir sürüme geçerken Udfora'yı kapatın ve yeni arşivdeki `install.sh` dosyasını çalıştırın. Eski kurulumu kaldırmak için kurulu klasördeki veya özgün arşivdeki `uninstall.sh` dosyasını çalıştırın. Belgeleriniz ve kişisel ayarlarınız korunur. Başka dosyaları kurulu program klasörüne eklemeyin. Beklenmedik değişiklikler varsa kurulum ve kaldırma durur.

Bütünlüğü doğrulamaya yardımcı olan `SHA256SUMS` dosyası imza yerine geçmez. Bu paket HEIC/HEIF çözücüsünü içermez. Bu fotoğrafları önce yerel bir araçla PNG'ye aktarın. LibreOffice gerektiren belgeler için dağıtımınızın yazılım yöneticisini kullanın. Udfora bileşen indirmez veya kurmaz.

### Fedora, Ubuntu, Debian ve Linux Mint

Fedora için `.rpm`, Ubuntu, Debian veya Linux Mint için `.deb` dosyasını seçin. Intel ve AMD 64 bit işlemciler için etiketler `x86_64` veya `amd64`, ARM için `aarch64` veya `arm64`. Dağıtımınız paketin istediği glibc sürümünü sağlamıyorsa kurulumu durdurun. Sistem kitaplıklarını elle değiştirmeyin. Beta paketleri imzasızdır.

Dosyayı sisteminizin paket yöneticisiyle açın. Kurulumdan sonra her kullanıcı Udfora'nın **Ayarlar** bölümünden sağ tık komutlarını etkinleştirebilir. Güncellemeyi paket yöneticisinden yapın. Kaldırmadan önce aynı bölümden komutları kapatın. Sistem paketi kullanıcıların ev dizinlerini değiştirmez. Erken kaldırdıysanız özgün arşivdeki `bin/udfora menu uninstall` komutunu o hesapla çalıştırabilirsiniz.

Fedora 45 denemesinde doğrudan RPM imzasız paketi reddetti. DNF yerel paketi üretici imzasını doğrulamadığı uyarısıyla kurdu. İmza isteyen bir sistemde güvenlik ayarlarını değiştirmeyin. Deneme için yalnız güvendiğiniz, özeti doğrulanmış bir kopyayı kullanın. Minimal KDE kurulumunda UDF'yi açmak için `kde-open` ve bir UDF ilişkilendirmesi, sonuçları görmek için masaüstü bildirimleri veya KDialog gerekir.

### Dosya yöneticileri

Bir veya birden fazla **yerel** belge seçin. **UDF'ye dönüştür ve aç**, yazılan UDF'yi sistemde seçtiğiniz uygulamaya iletir. Uygulama seçilmediyse UDF'ye sağ tıklayıp **Birlikte aç** ile UYAP Doküman Editörü'nü seçin. Açma hatası oluşturulan belgeyi silmez. Aynı adlı mevcut UDF korunur. Otomatik mod bazı belgeleri sayfa görüntülerine dönüştürür. Bu çıktılarda metin arama ve düzenleme kullanılamayabilir.

| Dosya yöneticisi / File manager | Türkçe | English | Kullanıcı dizini / User directory |
| --- | --- | --- | --- |
| KDE Dolphin | Udfora | Udfora | `$XDG_DATA_HOME/kio/servicemenus` |
| GNOME Dosyalar / Files | Betikler | Scripts | `$XDG_DATA_HOME/nautilus/scripts` |
| Cinnamon Nemo | Sağ tık menüsü | Context menu | `$XDG_DATA_HOME/nemo/actions` |
| XFCE Thunar | Gönder | Send To | `$XDG_DATA_HOME/Thunar/sendto` |
| MATE Caja | Betikler | Scripts | `$XDG_CONFIG_HOME/caja/scripts` |

Kaldırma işlemi Udfora komutlarını siler. Dosya yöneticisinin izlediği ortak klasörler boş kalsalar da korunur. Komutlar görünmüyorsa dosya yöneticisini yeniden açın. Kişisel betikler ve Thunar'ın `uca.xml` ayarları korunur. Uzak konumlarda önce belgeyi güvenilir bir yerel klasöre kopyalayın. Nautilus ve Caja'da adında satır sonu olan dosyalar için Udfora'daki dosya seçiciyi kullanın. Wayland'da **Ctrl+O** ile birden çok dosya seçip **Ctrl+Enter** ile dönüştürün. GNOME denemesinde Nautilus'tan sürükleme çalışmadı. Sistem dosya seçicisi AT-SPI erişilebilirlik ağacında göründü. Udfora penceresindeki düğmeler görünmedi. Ekran okuyucuyla tüm iş akışı henüz doğrulanmadı.

## English

The [beta packages](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.2) are unsigned. The ARM64 installer and menu still need physical device checks. [Pardus 25](USAGE-EN.md#pardus-25) uses the same DEB. Use trusted builds and choose one installation method per account. The file-manager commands work with the Udfora window closed.

### Per-user installation

1. Extract the matching `.tar.gz` package into a new directory. See `package.txt` for the CPU architecture and minimum glibc version.
2. Run `install.sh` as a regular user. From a file manager, check the executable permission and use **Run as a Program** if needed. The installer copies Udfora under `$XDG_DATA_HOME/udfora/portable` and registers both actions. The data and configuration directories default to `~/.local/share` and `~/.config`.
3. Open Udfora from the applications menu and check local rendering components in **Settings**. Close the window. Right-click a sample TXT file, choose **Convert to UDF** and inspect the UDF next to the original.
4. To update, close Udfora and run the new archive's installer. To remove it, run `uninstall.sh` from the installed directory or the original archive. Documents and personal settings remain. Keep the installation directory for Udfora files only. Setup stops if it encounters unexpected changes.

The checksums detect changed files. They cannot establish who built the package. Beta packages omit the HEIC/HEIF decoder. Export affected photos to PNG locally. Install LibreOffice through your software manager for conversions requiring that renderer. Udfora never downloads or installs a component.

### Fedora, Ubuntu, Debian and Linux Mint

Choose the `.rpm` for Fedora or the `.deb` for Ubuntu, Debian or Linux Mint. Use `x86_64` or `amd64` for 64-bit Intel and AMD, `aarch64` or `arm64` for 64-bit ARM. Stop if your distribution cannot satisfy the glibc requirement. Do not replace system libraries manually. The beta packages are unsigned.

Open the file in your package manager and enable the file-manager commands in Udfora **Settings** for each account that needs them. Use the package manager for updates. Disable the actions in Settings before removal. System package operations leave user profiles alone. If the package was removed first, run `bin/udfora menu uninstall` from the original portable archive as the affected user.

In the Fedora 45 lab, the RPM client refused the unsigned package. DNF installed the local file with a warning that it skipped signature verification. Respect signature policy. Use only a trusted, checksum-verified local test copy. Minimal Plasma installations need `kde-open` and a UDF association for opening files, plus a desktop notification service or KDialog for feedback.

### File-manager commands

Use the table above to locate both actions. Select one or more local documents. **Convert to UDF and Open** hands successfully created documents to your chosen UDF handler. If none is configured, right-click a UDF, choose **Open With** and select UYAP Document Editor. Open failures leave the output in place. Existing UDF files are protected. Auto can store pages as images, which may prevent editing or searching text.

Removing the commands keeps the file managers’ shared directories in place, even when empty. Reopen the file manager if it has cached the old menu. Custom scripts and Thunar's `uca.xml` remain intact. Copy remote documents into a trusted local folder first. Use Udfora’s file picker for names with embedded newlines in Nautilus or Caja. On Wayland, press **Ctrl+O** to select several files and **Ctrl+Enter** to convert. The GNOME test showed a drag offer from Nautilus without acceptance by the window. AT-SPI exposed the portal file chooser but none of the Iced window controls. Full screen reader operation remains unverified.

## Maintainers

Build on the target Linux architecture using the locked Rust toolchain, an offline Cargo cache, GNU tar, gzip, GNU coreutils, bash, binutils, jq, desktop-file-utils and either dpkg-deb or rpmbuild, rpm2cpio and cpio. The script always builds the portable archive. It selects DEB when dpkg-deb is available and RPM otherwise. Set `UDFORA_LINUX_PACKAGES=deb`, `rpm` or `both` to select explicitly. Provide a **new output directory**. Packaging and the isolated smoke test require no root access.

```sh
packaging/linux/build.sh /tmp/udfora-linux-build
packaging/linux/test.sh /tmp/udfora-linux-build
# Optional. Requires bubblewrap, user namespaces and installed DEB dependencies.
packaging/linux/test-deb.sh /tmp/udfora-linux-build
```

- The portable package targets glibc desktops. The desktop uses X11 or Wayland libraries, xkbcommon and installed fonts. The installer needs `shared-mime-info`. Commands use `xdg-utils`, desktop notifications and an optional dialog fallback. Application file pickers can require a working desktop portal.
- The package registers the extension as `application/udf`. It never chooses a handler. The per-user installer updates the user MIME database. System packages delegate cache updates to standard distribution triggers. The payload contains no maintainer scripts or user home edits.
- Keep document selections as absolute arguments. GIO and Dolphin check the program path before expanding a literal percent. For paths containing a percent, the generated command uses GNU `env -C` with an explicit directory. [Nemo 6.0.2](https://github.com/linuxmint/nemo/blob/6.0.2/libnemo-private/nemo-action.c) expects `%%` for a literal percent. Nautilus and Caja scripts cross-check the native path and URI lists because the manager may expand `%F` inside a document name before invoking the script.
- All three formats carry Udfora's GPL-3.0-or-later text, earlier Apache notice, third-party notices and licensing review. Find them in `licenses/` or `/usr/share/doc/udfora/`. Before redistribution resolve any open items in `dependencies/REVIEW.tsv` and supply complete corresponding source with the same build configuration under the project's licensing policy. The local DEB maintainer address is a reserved placeholder. Replace it with a monitored contact before publishing.
- The builder detects amd64 and arm64 ELF binaries. To package a prebuilt pair, set `UDFORA_BIN_DIR` to a trusted directory containing both binaries compiled with `--no-default-features`. A staged tree from `scripts/package-notices.sh` can be reused with `UDFORA_NOTICES_DIR`. For a cross-build, set `UDFORA_RUNNER` to one absolute emulator path and supply the matching sysroot using the emulator's own environment, such as `QEMU_LD_PREFIX`. The builder runs only the CLI version and format checks through that emulator. Use `package.txt` to check the actual glibc floor.
- Run the smoke tests on the target architecture. The first uses a temporary HOME and checks the portable lifecycle, ownership conflicts, source preservation, local MIME handling and the extracted system package contents. It checks executable bytes against the portable copy. The second runs dpkg inside a disposable user and network namespace with a private database populated from the installed dependency versions. It checks installation, reinstallation, account action registration, conversion, action removal and purge. Test the distribution's GUI installer and system cache triggers separately in a clean VM before release.
- A per-user archive keeps the CLI path stable between upgrades. DEB and RPM add distribution dependency handling. Our [RPM spec](../packaging/linux/udfora.spec) packages the verified payload and keeps ELF dependency generation enabled. It is an application RPM, independent of the Fedora repositories. In a disposable Fedora installation, install the matching RPM with the system package manager, inspect dependencies, run `rpm -V udfora`, test both actions in Dolphin, reinstall, remove the actions and uninstall. Verify the documents survive, the MIME and launcher entries disappear and no background process remains. Repeat on each RPM distribution before claiming support. An [AppImage](https://docs.appimage.org/reference/best-practices.html) needs a stable external launcher across mounts and updates. [Flatpak filesystem permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html) and host renderer access require a separate integration design. Neither is included here.

### Pardus 25.2

The [current amd64 DEB](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-amd64.deb) uses the same package dependencies as beta 1. The following test record covers **v0.1.0-beta.1**. Its [amd64 DEB](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.deb) has SHA-256 `6f2fd247daded50e77f51d03f0956b4b444d8df35026ea318718a74df6a8794c`. The [Pardus 25 series](https://pardus.org.tr/surumler/) uses the same package as Debian. This is a local compatibility check, with no endorsement from Pardus.

- Isolated x86-64 userspace from the signed Pardus indices for [yirmibes](https://depo.pardus.org.tr/pardus/dists/yirmibes/InRelease) and [yirmibes-deb](https://depo.pardus.org.tr/pardus/dists/yirmibes-deb/InRelease), with base-files 13.8+pardus25.2.2, libc6 2.41, X11 on a virtual display and an isolated session bus. The kernel came from the Linux host. File ownership was simulated during package management. No network was available during conversion.
- APT installed the DEB and resolved dependencies. Package audit, dependency and integrity checks succeeded. [Pardus Package Installer](https://apps.pardus.org.tr/app/pardus-package-installer) 0.7.1 displayed the package and version. The graphical authorization step was not exercised.
- With the Udfora window closed, Thunar 4.20.2 **Send To** and Nautilus 48.3 **Scripts** each converted the same synthetic DOCX through the visible menu. The Iced window also converted it in Automatic mode. All three produced byte-identical, structurally valid UDFs and preserved the original SHA-256. The simple input required no LibreOffice. This test makes no assertion about the official editor, signing, a physical desktop, Wayland or ARM64.
- Menu removal cleared the nine user-level registrations. APT removed Udfora and dependency checks passed afterwards.
- Both distributed DEBs require libc6 ≥ 2.39. The checked `yirmiuc-deb` index for Pardus 23 provides 2.36. Do not force this package onto that release.

### Targeted Phase 05 checks

- Ubuntu 24.04 x86-64, private GNOME Shell 46.0 Wayland session nested on Xvfb, software rendering and no X display in the clients. The picker and the Nautilus 46.4 script with Udfora closed produced identical UDFs from two Unicode filenames. Both decimal values were checked. Dragging the same selection between two Nautilus windows worked. No Udfora process remained.
- Fedora 45 x86-64, isolated DNF and RPM transactions, plus a QEMU guest with Dolphin 26.08.2 on Xvfb. Both menu actions, multi-file delivery, missing association, collision handling and drag into Iced were exercised. An isolated test handler checked delivery. The minimal session lacked a working desktop notification service. Only the package and menu lifecycle was repeated on Fedora after the final DOCX print check.
- Linux Mint 22.3 Nemo 6.6.3 packages on an isolated Ubuntu 24.04 X11 session. Removing commands while Nemo was open had closed the file manager. Grouping the Nemo changes and preserving the shared directory fixed the observed case. Four sessions exercised eight removals, including live reinstallation, multi-file conversion and duplicate handling. A full Mint installation remains untested.
- Debian 13.8 userspace in a disposable x86-64 VM with a Fedora kernel. Local DEB installation, same-version reinstallation, the nine menu files, native Iced window and package purge were checked. This does not cover the distribution's GUI installer.
- ARM64 builds require native testing. The initial cross-platform results below apply to the earlier laboratory versions. Test the actual package and desktop session before deployment.

### Phase 04 Linux evidence

The x86-64 Ubuntu lab used private user profiles, a private D-Bus session and a disconnected network namespace. A synthetic UDF handler validated the received files. The runs checked TXT conversion, exact text, file selection and handler delivery. Official editor rendering and signing need separate checks.

| File manager | X11 under Xvfb | Nested Weston 13 |
| --- | --- | --- |
| Dolphin 23.08.5 | Both actions, two files | Native Wayland, convert and open |
| Nautilus 46.4 | Both actions, two files | Native Wayland, convert and open |
| Nemo 6.0.2 | Both actions, two files | Native Wayland, convert and open |
| Thunar 4.18.8 | Both actions, two files | Native Wayland, convert and open |
| Caja 1.26.3 | Both actions, two files | XWayland, convert and open. Direct Wayland failed to open a display. |

For a native desktop check, close Udfora, select two synthetic TXT files with spaces, Turkish characters, quotes and a literal `%F`. Run each action on a fresh pair. Verify text in each UDF and check source hashes. Repeat with an existing UDF beside the first file. Its bytes must remain intact while the second document converts. Check both a configured UDF handler and an unconfigured profile. Remove the integration and confirm the actions disappear after reopening the manager. Repeat on each architecture and record the desktop session type, handler, application versions and package checksums.

### Integration references

- [Freedesktop base directories](https://specifications.freedesktop.org/basedir/latest/) and [desktop command argument rules](https://specifications.freedesktop.org/desktop-entry-spec/latest/exec-variables.html).
- [Dolphin service menus](https://develop.kde.org/docs/apps/dolphin/service-menus/), [Thunar Send To](https://docs.xfce.org/xfce/thunar/send-to/), [Nemo action format](https://github.com/linuxmint/nemo/blob/master/files/usr/share/nemo/actions/sample.nemo_action) and [Caja file manager](https://github.com/mate-desktop/caja/blob/master/src/file-manager/fm-directory-view.c).
- [Debian packaging policy](https://www.debian.org/doc/debian-policy/ch-maintainerscripts.html) covers maintainer scripts and noninteractive package operation.
