# macOS and Finder

> [!NOTE]
> **macOS — Geliştirme aşamasında**
>
> Henüz indirilebilir bir macOS sürümü yok. [Dağıtım değerlendirmesi](../../docs/LICENSING.md#sdk-derived-files) sürüyor. Aşağıdaki yönergeler yalnızca kendi yerel derlemeniz içindir.
>
> **macOS — In progress**
>
> There is no macOS download yet. See the [redistribution review](../../docs/LICENSING.md#sdk-derived-files). The following instructions apply to private local builds only.

## Türkçe

Bu yerel deneme paketi Developer ID ile imzalanmadı ve Apple noter onayı almadı. Gatekeeper çalıştırmayı engellerse güvenlik ayarlarını değiştirmeyin. Denemeler için yalnızca sentetik belge kullanın.

1. İşlemcinize uygun DMG’yi açın. Evrensel paket Apple Silicon ve Intel için ayrı kod içerir. `Udfora.app` dosyasını Uygulamalar’a veya kendi hesabınızdaki Uygulamalar klasörüne kopyalayın. Disk görüntüsünü çıkarın. Uygulamayı kalıcı konumundan açın.
2. **Ayarlar → Sağ tıklama menüsü → Ekle**’yi seçin. Finder’da desteklenen bir veya birkaç dosyaya sağ tıklayın. **Hızlı Eylemler → UDF'ye dönüştür** ya da **UDF'ye dönüştür ve aç**’ı seçin. Udfora’yı açık tutmanız gerekmez. Görünmüyorsa Servisler’i ve Sistem Ayarları’ndaki Finder genişletmelerini kontrol edin. [Apple’ın Finder kılavuzu](https://support.apple.com/tr-tr/guide/mac-help/mchl97ff9142/mac) menünün dosya türüne göre değiştiğini açıklar.
3. Otomatik mod çıktıyı belgenin yanına kaydeder. Aynı adlı UDF varsa üzerine yazmaz. Görsel koruma aramayı ve düzenlemeyi engelleyebilir. Açma başarısız olursa oluşan dosyayı Finder’da **Birlikte Aç** ile UYAP Editörü’nde açın.
4. Güncellemeden önce uygulamayı kapatın. Eski uygulamanın yerine yeni kopyayı taşıyın. Konum veya menü dili değiştiyse menüyü yeniden ekleyin. Silmeden önce **Ayarlar → Sağ tıklama menüsü → Kaldır**’ı seçip onaylayın. Sonra uygulamayı Çöp Sepeti’ne taşıyın.

LibreOffice ile UYAP Editörü ayrı uygulamalardır. Bu pakette HEIC/HEIF çözücüsü yoktur.

## English

These local test builds have no Developer ID signature or Apple notarization. If Gatekeeper blocks execution, respect the security policy. Use only synthetic documents for tests.

1. Open the appropriate DMG. The universal build contains both Apple silicon and Intel code. Drag `Udfora.app` to Applications or your own `~/Applications` folder. Eject the image and launch the installed copy.
2. Choose **Settings → Context menu → Install**. In Finder, select one or several files. Right-click and choose **Quick Actions → Convert to UDF** or **Convert to UDF and Open**. Check Finder extensions and Services in System Settings if the entries are missing.
3. Auto writes beside the input and refuses a name collision. Page images can lose search and editing. An opening failure leaves a valid conversion on disk. Use **Open With** to select the UYAP Editor or another suitable viewer.
4. To update, quit the application and replace the bundle. Reinstall the menu after changes to location or language. To uninstall, choose **Settings → Context menu → Remove**, confirm, quit, then move the app to Trash.

LibreOffice and the UYAP Editor are separate installations. Check local rendering availability in Settings. The test build omits HEIC/HEIF.

## Scope of the integration

Two [Automator Quick Actions](https://support.apple.com/en-my/guide/automator/aut73234890a/2.10/mac/15.0) live in `~/Library/Services`. Each invokes the sibling CLI in `Contents/MacOS` with the Finder selection as separate arguments after `--`. Auto and result reporting are explicit. No app needs to stay open. The bundle claims no UDF association. The optional helper scripts `install-quick-actions.sh` and `uninstall-quick-actions.sh` accept the absolute path to the CLI. They use the same guarded operations as Settings. Removal preserves unrelated workflow contents.

If the app has already been deleted, reinstall a trusted copy to remove the actions. Alternatively, inspect the two workflows in Services and move only the original Udfora bundles to Trash. Their Info.plist identifiers are `io.github.udfora.menu.convert` and `io.github.udfora.menu.convert-open`. Preserve local changes.

This recipe targets direct distribution. The app does not request broad file-access entitlements. macOS permissions can separately limit Finder, Automator, the CLI and the local renderer. Test access to the selected source and creation beside it, including protected folders. Never grant Full Disk Access just to make a test pass. App Sandbox distribution would require a separate access design for user-selected URLs, output folders, helper processes and persistent bookmarks.

## Rebuild and native verification

Use macOS, Xcode Command Line Tools, a local Rust toolchain with the requested targets and a populated Cargo cache. The build targets macOS 11 or later. This deployment target is not a tested version floor. Each command needs a new output directory.

```bash
bash packaging/macos/build.sh build-mac-arm arm64
bash packaging/macos/build.sh build-mac-intel x86_64
bash packaging/macos/build.sh build-mac-universal universal
bash packaging/macos/test-bundle.sh build-mac-universal
```

The build uses `--locked --offline --no-default-features`. It checks executable architectures, linked library paths, bundle metadata and the disk image. The [universal build](https://developer.apple.com/documentation/apple-silicon/building-a-universal-macos-binary) combines both Rust targets with `lipo` for each binary. `UDFORA_BIN_DIR` can point at trusted, matching codec-free `udfora` and `udfora-desktop` binaries. A universal override must supply both slices in each executable. `UDFORA_NOTICES_DIR` can point at a fresh output of `scripts/package-notices.sh`. Use absolute paths.

The native check verifies `SHA256SUMS`, mounts the DMG read-only, copies the app into temporary storage and ejects the image before testing the copy. It checks the CLI, temporary Services folder, language change, cleanup, source preservation, collisions and synthetic text conversion. To also run the installed workflow using Automator from a test console, set `UDFORA_TEST_AUTOMATOR=1` for the test command. It may show a notification. It checks the output values and the original bytes for two selected files. No workflow is registered in the user's real Services folder.

Test Finder separately under both Apple silicon and Intel. Start with a new test account, exercise the drag install, upgrade, both actions with Udfora closed and removal. Check Unicode, spaces, apostrophes, multi-file batches, malformed documents, file collisions, denied permissions, missing UDF handlers, VoiceOver and Retina displays. Record native launch, Finder actions, installation, UYAP and e-signature checks separately. A successful Automator invocation leaves Finder menu visibility untested.

## Distribution controls

The script creates a local `.app` and a read-only compressed DMG. It does not submit software to Apple. A linker-created ad-hoc signature is not a distribution identity. An authorized distribution process would need to sign the nested CLI first, then the app using a Developer ID Application identity, hardened runtime and secure timestamp. Rebuild and sign the disk image, submit the final container with `notarytool` only under explicit authorization, check the result, staple and test Gatekeeper on a clean machine. Do not remove quarantine attributes. See Apple’s [signing](https://developer.apple.com/documentation/xcode/creating-distribution-signed-code-for-the-mac/), [packaging](https://developer.apple.com/documentation/xcode/packaging-mac-software-for-distribution), [notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/) and [distribution](https://developer.apple.com/macos/distribution/) guidance.

Use these checks for a future signed build.

```bash
codesign --verify --strict --verbose=2 Udfora.app/Contents/MacOS/udfora
codesign --verify --deep --strict --verbose=2 Udfora.app
spctl --assess --type execute --verbose=2 Udfora.app
xcrun stapler validate Udfora.dmg
```

External distribution using Developer ID requires the relevant [developer membership](https://developer.apple.com/support/compare-memberships/) and credentials. Check [notarization requirements](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) and current fee waivers. An eligible developer can build the reviewed source locally under local policy. Do not disable Gatekeeper or remove quarantine to open this build.

Udfora uses GPL-3.0-or-later. See `Udfora.app/Contents/Resources/licenses` for the license, preserved notices and dependency records. Before distributing binaries provide the matching corresponding source and installation scripts under the terms in `licenses/docs/LICENSING.md`.
