# Windows 10 and 11

## Türkçe

[Windows x64 ve ARM64 paketleri](../../docs/USAGE-TR.md#windows-10-ve-11) imzasızdır. İki mimaride de [otomatik testler geçti](https://github.com/efeerrim/udfora/actions/runs/52000262990). Kurulum ve sağ tık komutları henüz fiziksel cihazda doğrulanmadı. Windows güvenlik ilkesi çalıştırmayı engellerse korumaları kapatmayın. Yalnızca sentetik belgeler kullanın.

1. Udfora’yı kapatın. İşlemcinize uygun `setup-unsigned.exe` dosyasını açın. Kurucu yalnızca bu hesap için Başlat kısayolu ekler. **Dosya Gezgini sağ tıklama komutları** ilk kurulumda seçilidir. Windows PowerShell kullanımı kısıtlıysa bu seçimi kaldırın.
2. Uygulama kapalıyken bir belgeye sağ tıklayın. Windows 11’de **Daha fazla seçenek göster**’i açın. **UDF'ye dönüştür** veya **UDF'ye dönüştür ve aç** komutunu seçin. Çıktı kaynak klasörüne yazılır. Ad çakışırsa mevcut UDF korunur. Görsel koruma kullanıldığında metin arama ve düzenleme kaybolabilir.
3. Dönüşüm ile açma ayrı sonuçlardır. Varsayılan UDF uygulaması yoksa oluşturulan dosyayı **Birlikte Aç** ile UYAP Editörü’nde açın. Udfora varsayılan uygulamayı değiştirmez.
4. Menüyü yönetmek için **Ayarlar → Sağ tıklama menüsü → Ekle / Kaldır**’ı kullanın. Güncellemek için kurucuyu tekrar çalıştırın. Kurucu mevcut menü seçimini korur. Kaldırmak için Windows’un Uygulamalar ayarlarını kullanın.

Taşınabilir ZIP’i boş bir klasöre çıkarıp `udfora-desktop.exe` dosyasını açın. Menü isteğe bağlıdır. Taşımadan veya silmeden önce menüyü ayarlardan kaldırın. Kurulu ve taşınabilir kopyalar aynı kullanıcı menüsünü paylaşır. LibreOffice ve UYAP Editörü ayrı uygulamalardır. Bu pakette HEIC/HEIF çözücüsü yoktur.

### Gerçek cihaz denemesi

Beta paketleri imzasız. Windows veya kurum politikası kurulumu durdurursa korumaları kapatmayın. Yayımlayıcı adı ve indirme özeti güvenilir bir imza sağlamaz. Windows 11'de **Daha fazla seçenek göster** içindeki komutları deneyin. İlk menü için gereken IExplorerCommand uzantısı bu pakette yok. Windows ARM64 sürümü ARM64 uygulamaları ve 32 bit kurulum başlatıcısı içerir. Windows 10 ARM64 cihazda x64 uygulamayı denemeyin.

Deneme hesabında iki sentetik belgeyi birlikte seçin. Adlarda Türkçe harf, boşluk, `&` ve `%F` olsun. Dönüştürmeyi uygulama kapalıyken çalıştırın. Aynı işlem ikinci kez yapıldığında ilk çıktılar değişmemeli. **Dönüştür ve aç** denemesini ayrı bir boş klasörde tekrarlayın. UYAP açılmadığında çıktıların geçerliliğini ve açma uyarısını ayrı kaydedin. Başlıkları, sayıları ve sayfa sayısını orijinallerle karşılaştırın. Sağ tık kaydını kaldırın, uygulamayı kaldırın ve belgelerin korunduğunu doğrulayın. Gerçek imza atmayın.

## English

[Windows x64 and ARM64 packages](../../docs/USAGE-EN.md#windows-10-and-11) are unsigned. Both architectures [passed automated tests](https://github.com/efeerrim/udfora/actions/runs/52000262990). Installation and context menu actions still need physical device checks. Start with synthetic documents. Respect Windows security policy. If it blocks execution, stop and obtain a trusted build.

- Close Udfora before installing or updating. Run the matching `setup-unsigned.exe` for a Start shortcut and two optional per-user Explorer commands. **Explorer right-click commands** is selected on first install. Clear it where Windows PowerShell is restricted. Updates remember the current menu state. Remove the app in Windows Settings → Apps.
- With Udfora closed, right-click a document. On Windows 11 choose **Show more options**. Choose **Convert to UDF** or **Convert to UDF and Open**. Auto saves beside the input and refuses a name collision. Pages saved as images can lose search and editing. The result window closes after 15 seconds or on Enter.
- If opening fails, keep the converted UDF. Use **Open with** to select the UYAP Editor or another suitable application. The installer leaves default file associations unchanged.
- For portable use, extract the whole ZIP to a new folder. Open `udfora-desktop.exe`. Choose **Settings → Context menu → Install / Remove**. Remove the commands before moving or deleting the folder. Both copies share one set of user commands.
- LibreOffice and the UYAP Editor remain separate installations. Check local rendering availability in Settings. Test packages omit HEIC/HEIF.

## Registration and limits

The CLI registers both verbs below `HKCU\Software\Classes\SystemFileAssociations\.EXT\shell` using a fixed Windows PowerShell command with no profile. Titles and the absolute executable path are passed as Unicode data. The command stored in each verb launches the CLI directly with `--mode auto`, `--notify` and `-- "%1"`. A percent sign in the executable location is refused because Explorer expands placeholders. Selected source names can contain percent signs.

[Document selection](https://learn.microsoft.com/en-us/windows/win32/shell/how-to-employ-the-verb-selection-model) starts one invocation per file, normally up to 15 selected items. For larger sets, mixed extensions or one combined report, use desktop batch conversion. The application manifest requests [long-path support](https://learn.microsoft.com/en-us/windows/win32/fileio/maximum-file-path-limitation) and per-monitor DPI handling. Long paths also depend on system policy and the shell. Udfora leaves that policy unchanged.

The installer stages both binaries in `%LOCALAPPDATA%\Programs\Udfora.next`, checks the previous package identity and swaps into `Udfora`. A directory containing personal files blocks an update before any move. The installer attempts to restore the previous folder on failure. Inspect any leftover `.previous` or `.next` directory before retrying. Uninstall deletes known payload files only. Inconsistent or foreign menu entries are protected. Administrative wrappers call the same CLI. Registry exports from `udfora menu export` are for inspection. Manual imports lack ownership checks.

Administrators can use `/S` for silent setup and `/NOEXPLORER` to clear the menu selection. Clearing it during an upgrade removes this installation’s existing menu through the CLI. This removal still needs Windows PowerShell.

## Rebuild and native checks

Use Git Bash with a configured MSVC Windows SDK, Rust target, locked dependency cache, NSIS 3.09+ and 7-Zip or zip. Prepare dependencies on a build machine before the offline build. `x86_64` and `aarch64` select their respective MSVC targets. The NSIS bootstrap is x86 Unicode. On ARM64 the bootstrap depends on [Windows emulation](https://learn.microsoft.com/en-us/windows/arm/apps-on-arm-x86-emulation).

```bash
bash packaging/windows/build.sh build-win-x64 x86_64
bash packaging/windows/build.sh build-win-arm64 aarch64
```

`UDFORA_BIN_DIR` can point at trusted, matching codec-free binaries named `udfora.exe` and `udfora-desktop.exe`. `UDFORA_NOTICES_DIR` can point at a fresh output of `scripts/package-notices.sh`. Use absolute paths. For a GNU x64 cross-build link the icon and [manifest](https://learn.microsoft.com/en-us/windows/win32/sbscs/application-manifests) into both executables.

```bash
set -eu
mkdir build-rc
res="$PWD/build-rc/udfora.o"
(cd packaging/windows && x86_64-w64-mingw32-windres -J rc -O coff udfora.rc "$res")
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
target=x86_64-pc-windows-gnu
for exe in udfora udfora-desktop; do
    pkg=udfora-cli
    if [[ $exe == udfora-desktop ]]; then pkg=udfora-desktop; fi
    scripts/package-rust.sh rustc --target "$target" --release --no-default-features --offline --locked \
        -p "$pkg" --bin "$exe" -- -C "link-arg=$res" -C link-arg=-Wl,--no-insert-timestamp
done
# Point WIN_NOTICES at the reviewed compiler, runtime and NSIS notices.
UDFORA_TOOLCHAIN_NOTICES="${WIN_NOTICES:?}" UDFORA_BIN_DIR="$PWD/target/$target/release" \
    bash packaging/windows/build.sh build-win-gnu x86_64
```

`pwsh -NoProfile -File packaging/windows/test-menu.ps1` runs an in-memory registry test. The next command actually installs, updates and removes Udfora. Run it **only on a clean disposable Windows test profile**, using 64-bit PowerShell and a locally built package.

```powershell
$setup = (Get-Item .\build-win-x64\*-setup-unsigned.exe).FullName
.\packaging\windows\test-install.ps1 -Setup $setup -DisposableProfile
```

Separately test Explorer on Windows 10 and 11 with the GUI closed. Check both actions, single and multiple files, Turkish letters, spaces, `%`, `&`, 260+ character paths, name collisions, malformed files, cancellation and missing UDF associations. Compare originals byte-for-byte, inspect the UDF and check registry cleanup. Record native build, launch, Explorer use, installation and removal, UYAP and e-signature results separately. Cross-compilation and script tests give no native assurance.

The installer exercise invokes `test-conversion.ps1` from the same directory. To check a portable build separately in a disposable profile, use the commands below. The helper compares two exact synthetic outputs, checks the default mode, validates both UDFs and checks name collisions. It cleans only its temporary folder. A command-line pass covers that invocation path. Record Explorer, UYAP and the GUI separately.

```powershell
.\packaging\windows\test-conversion.ps1 -Cli .\Udfora\udfora.exe
# Optional long paths. Requires PowerShell 7 and a compatible file system.
.\packaging\windows\test-conversion.ps1 -Cli .\Udfora\udfora.exe -LongPath
```

[Long paths](https://learn.microsoft.com/en-us/windows/win32/fileio/maximum-file-path-limitation) depend on the manifest, OS policy and the shell. Never change host policy during verification. The NSIS bootstrap is 32-bit and [uses x86 emulation on Windows on Arm](https://learn.microsoft.com/en-us/windows/arm/apps-on-arm-x86-emulation). Its payload matches the chosen CPU. Both architectures require actual launch tests.

## Modern menu and distribution

The beta uses the conventional per-user installer and portable ZIP. MSI would add an enterprise deployment project. The Windows 11 top-level menu still needs a native [IExplorerCommand handler and package registration](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/integrate-packaged-app-with-file-explorer). Build and test separate x64 and ARM64 handlers. Register `windows.comServer` and `windows.fileExplorerContextMenus` in a full MSIX or [external-location identity package](https://learn.microsoft.com/windows/apps/desktop/modernize/grant-identity-to-nonpackaged-apps). The handler should pass the selected IShellItemArray paths to one bounded CLI batch and leave conversion outside Explorer. Test installation, cancellation, updates and removal on native systems before replacing the classic verbs. No COM handler or MSIX ships here.

Unsigned files can trigger [SmartScreen warnings or policy blocks](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation). Stop on a policy block. For release sign both executables before packaging, include their final checksums, sign the installer, timestamp and verify trust on a clean machine. Future distribution requires approved identities, [trusted MSIX signatures](https://learn.microsoft.com/en-us/windows/msix/package/signing-package-overview) when applicable, independent [Authenticode verification](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool) and clean-host checks. This build signs nothing. [NSIS](https://nsis.sourceforge.io/License) and its zlib compression module retain their own notices, copyright 1999–2026 NSIS contributors. Udfora uses GPL-3.0-or-later. See `LICENSE.txt`, `NOTICE.txt`, `THIRD-PARTY-NOTICES.md` and `licenses.zip`. Before distribution provide the matching corresponding source and installation scripts on the terms described in `licenses/docs/LICENSING.md`.

For a public signed installer, [Microsoft's options](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) include a trusted certificate or a managed signing service. Eligibility, verification and fees vary. An unsigned ZIP still contains unsigned executables. Use a reviewed source build when permitted by local policy. Do not disable SmartScreen.

### Local cross-build provenance

Use the repository's `scripts/package-rust.sh rustc` wrapper when supplying binaries from another host. It remaps build paths and the builders check the result. Add the actual linked runtime and installer notices via `UDFORA_TOOLCHAIN_NOTICES` pointing to a fresh directory of plain notice files. Check the contents of `licenses.zip` in both artifacts. The Linux-based x64 build uses GCC MinGW. The ARM64 build uses LLVM MinGW with the UCRT. The platform packages keep their upstream copyright records, including [NSIS](https://nsis.sourceforge.io/License), [GCC runtime terms](https://gcc.gnu.org/onlinedocs/libstdc++/manual/license.html) or the [LLVM MinGW](https://github.com/mstorsjo/llvm-mingw) distribution as applicable. A native MSVC build needs its own runtime review.
