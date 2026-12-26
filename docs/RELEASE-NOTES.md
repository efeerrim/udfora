# Udfora v0.1.0-beta.1

[İlk kullanım](USAGE-TR.md) · [Getting started](USAGE-EN.md) · [Formats](../README.md#conversion-and-limitations) · [Source and packaging](DISTRIBUTION.md)

## Türkçe

Bu sürüm yerel deneme adayıdır. Henüz yayımlanmadı. Kurucularda yayıncı imzası ve macOS paketinde Apple noter onayı yok. Sistem kurulumu engellerse durun. Bir önceki özel 0.1.0 paketinin üzerine kurmadan önce o sürümün kaldırma adımlarını uygulayın. Yeni beta paketinin sürüm sırası 0.1.0'dan düşüktür.

- Dosya yöneticisinde **UDF'ye dönüştür** veya **UDF'ye dönüştür ve aç** komutunu kullanın. Varsayılan Otomatik mod, gerektiğinde sayfaları görüntü olarak saklar. Bu durumda metin aranamaz veya düzenlenemez. Güvenilir çıktı üretilemezse işlem durur.
- Beta ve varsayılan kaynak derlemesi 16 kaynak ailesi sunuyor. HEIC/HEIF için gereken HEVC çözücüsü kapalı. Office sayfa düzenini korumak için yerel LibreOffice kurulumu gerekebilir.
- Yerel baskıda yazı tipinin eksik karakter işaretine başvurulduğunda metin kopyalamak yanıltıcı olabilir. Udfora, LibreOffice’in doğrulanamayan çizimini saptadığında işlemi durdurur. Kaynak uygulamadan dışa aktardığınız PDF’yi büyütüp özellikle simgeleri ve rakamları kontrol edin.
- D16 örneğinin 10. sayfasında Writer baskısı fotoğraftan 23,9 punto kesiyor. Beta, Otomatik ve Görsel Koruma modlarında bu dosyayı reddediyor. Düzenlenebilir kopyada 75 kalemin beşi bir sayfa erken başlıyor. Bir sayfanın konumu önemliyse özgün uygulamada baskıyı kontrol edin. Güvendiğiniz, tam olduğunu gördüğünüz bir PDF'yi ayrı bir kaynak olarak deneyebilirsiniz.
- Önceki [100 sayfa ölçümleri](PHASE-05.md) aynı girdiler ve korunmuş çıktılar için geçerlidir. 1.200 ölçümün iki OCR hatası, basılı metin doğruluğu konusunda karar vermeye yetmez. [Baskı](PRINT-CHECK.md) ve [e-imza](IMZA-DENEMESI.md) kontrolleri gerçek donanım ve yetkili kullanıcı gerektirir.

## English

This is an unpublished local candidate. All installers lack a publisher signature. The universal DMG has no Apple notarization. Respect OS and organizational policy. An older private 0.1.0 build sorts above this prerelease. Remove that private build using its own instructions before a clean test.

| Target | Package | Verification limits |
| --- | --- | --- |
| [Linux](LINUX.md) x64, ARM64 | DEB, RPM and per-user archive | Check desktop integration on the actual distribution. ARM64 cross-builds and user-mode emulation cannot demonstrate a native graphical session. Use the picker where Wayland file drop is unavailable. |
| [Windows](../packaging/windows/README.md) x64, ARM64 | Per-user EXE and portable ZIP | Classic Explorer verbs. Use **Show more options** on Windows 11. The native Windows 10 and 11 [device checks](../packaging/windows/DEVICE-CHECK.md) are pending. |
| [macOS](../packaging/macos/README.md) | Universal DMG for Apple Silicon and Intel | An Automator test in a disposable home cannot demonstrate Finder menu visibility. Intel execution requires a device test. |

Auto preserves editable content where supported. Inspect its chosen mode, especially for page images, tables and small print. Explicit modes stay fixed. A failed viewer launch can leave a valid file saved. Compare the result in the official editor before relying on it. Prior editor observations apply only to those samples. No physical signature, print quality or legal filing is certified.

A LibreOffice export can copy a symbol correctly but display an empty box. The beta refuses the [observed missing-glyph case](LOCAL-RENDERING.md#missing-glyphs). Check the visible symbols and digits at high zoom in a PDF exported by the original application before converting that PDF.

### Distribution decision

1. **BLOCKER** for Mac binaries with their matching sources and the full vendor archive. Thirteen generated Apple binding sources still require a redistribution basis. Do not mix the full archive into the Linux and Windows set. The separate [source and notice review](LICENSING.md) explains the decision for each scope.
2. **BETA LIMITATION** includes unsigned installers, missing native hardware checks, unavailable physical tests, layout limits in editable mode and the optional HEVC decoder being off. All support statements are limited to the environment and documents actually tested.
3. **FUTURE IMPROVEMENT** includes a modern Windows 11 handler, broader Wayland file-drop and assistive-technology coverage. The classic menu and keyboard path remain available.

Udfora uses [GPL-3.0-or-later](../LICENSE). Preserve the [third-party notices](../THIRD-PARTY-NOTICES.md). Provide matching rebuildable source with binary downloads. SHA-256 files allow integrity checks against a trusted copy. They cannot authenticate the publisher.
