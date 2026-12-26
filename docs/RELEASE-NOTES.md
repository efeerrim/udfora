# Udfora v0.1.0-beta.2

[Türkçe](#türkçe) · [English](#english) · [Dosya türleri](../README.md#hangi-dosyaları-dönüştürebilirim) · [Formats](../README.en.md#supported-files) · [Distribution](DISTRIBUTION.md)

## Türkçe

**Bu sürümde neler değişti?**

Udfora’nın simgesi yenilendi. Açık ve koyu temalar yeni renk paletini kullanıyor. Kırmızı amblemi uygulamada, kurucuda ve ürün sitesinde görebilirsiniz. Dönüştürme motoru, dosya biçimleri ve ayarlar aynı kaldı. [İlk beta](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.1) ayrı olarak indirilebilir.

Udfora, 16 belge ve görsel ailesini bilgisayarınızda UYAP'ın imzasız `.udf` biçimine dönüştürür. Rust motoru, Iced masaüstü uygulaması ve komut satırı aynı kontrolleri kullanır. Dönüşüm için internet bağlantısı veya hesap gerekmez. Telemetri yoktur.

**Udfora bağımsızdır. Adalet Bakanlığı veya UYAP ürünü değildir.** Resmî sertifikası yoktur. Belgeleri imzalamadan veya sisteme yüklemeden önce resmî UYAP Doküman Editörü’nde açın. Her sayfayı, rakamı, tabloyu ve görseli kaynakla karşılaştırın.

### Kurulum ve ilk dönüşüm

- [Kurulum](USAGE-TR.md) · [Paketler](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.2) · [SHA-256 özetleri](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/SHA256SUMS)
- Linux için DEB, RPM ve kullanıcı arşivi, Windows için EXE ve taşınabilir ZIP bulunuyor. Tümü **imzasız**. Linux ARM64 ve her iki Windows sürümünde kurulum ve sağ tık henüz fiziksel cihazlarda doğrulanmadı. Güvenlik kurallarını devre dışı bırakmayın.
- Bir veya birkaç sentetik dosyaya sağ tıklayın. **UDF'ye dönüştür** ya da **UDF'ye dönüştür ve aç** komutunu seçin. Windows 11’de **Daha fazla seçenek göster** menüsüne bakın. Wayland’da sürükleme çalışmazsa dosya seçiciyi kullanın.
- Otomatik mod gerektiğinde sayfaları görüntü olarak saklayabilir. Bu durumda arama ve düzenleme kaybolabilir. Gerekli kontroller başarısız olursa işlem durur. Uygulama özgün dosyayı değiştirmez. Görüntüleyici açılmazsa kaydedilen UDF'yi ayrıca açabilirsiniz.

### Bilinen sınırlar

- Office sayfa düzeni için yerel LibreOffice gerekebilir. Baskıdaki eksik karakterler kopyalanan metinde doğru görünebilir. Udfora bilinen eksik karakter durumunu saptadığında işlemi durdurur. Kaynak uygulamadan aktardığınız PDF'lerde simgeleri ve rakamları büyütüp inceleyin.
- D16 denemesinde Writer, 10. sayfadaki fotoğrafın 23,9 puntosunu kesiyor. Otomatik ve Görsel Koruma bu dosyayı reddediyor. Düzenlenebilir çıktıda 75 kalemin beşi bir sayfa erken başlıyor. Konum önemliyse özgün uygulamada denetlediğiniz eksiksiz bir PDF'yi ayrı kaynak olarak deneyin.
- [100 sayfalık örneklerdeki sonuçlar](PHASE-05.md) yalnızca sınanan belgelere aittir. 1.200 ölçümdeki iki OCR okuma farkı tek başına baskı kalitesini belirlemez. [Fiziksel baskı](PRINT-CHECK.md) ve [e-imza](IMZA-DENEMESI.md) doğrulanmadı. Udfora imza atmaz, mevcut imzaları aktarmaz.
- HEIC/HEIF çözücüsü paketlerde yoktur ve kaynakta varsayılan olarak kapalıdır. Apple bileşenlerinin kaynak dağıtım hakları netleşene kadar macOS paketi ve tüm bağımlılıkları içeren arşiv dağıtılmıyor.

[GPL-3.0-or-later](../LICENSE) · [Linux ve Windows için eşleşen kaynak](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-windows-source.tar.gz) · [Üçüncü taraf bildirimleri](../THIRD-PARTY-NOTICES.md). Çevrimdışı derleme için bağımlılıkları içeren bu arşivi kullanın. Hata bildirimlerine yalnız sentetik örnek ekleyin.

---

## English

**What changed**

The red Udfora icon now appears in the desktop app, installer and website. Both themes use the new palette. The conversion engine, file formats and settings are unchanged. The [first beta](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.1) remains available separately.

Udfora converts 16 input families to unsigned UYAP `.udf` files on your computer. The native Iced app, command line and file-manager actions share one Rust engine. Conversion works offline without an account or telemetry.

**Udfora is independent of Türkiye’s Ministry of Justice and UYAP.** It has no official certification. Before signing or submitting any document, open the result in the official UYAP Document Editor. Compare every page, number, table and image with the source.

### Installation and first conversion

- [Installation](USAGE-EN.md) · [Packages](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.2) · [SHA-256 hashes](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/SHA256SUMS)
- Linux offers DEB, RPM and per-user archives. Windows offers EXE installers and portable ZIPs. All are **unsigned**. Installation and context menus still need physical device tests on Linux ARM64 and both Windows architectures. Respect security warnings and organizational policy.
- Right-click one or more synthetic files and choose **Convert to UDF** or **Convert to UDF and Open**. Look under **Show more options** on Windows 11. Use the picker where Wayland file drop is unavailable.
- Auto can preserve a complex page as an image. This can prevent text search and editing. A failed required check stops conversion. Originals stay intact. If the viewer fails to launch, you can still open a successfully saved file separately.

### Known limits

- Office layouts may require a local LibreOffice installation. A symbol can copy correctly but print as a blank box. The beta refuses the [known missing-glyph case](LOCAL-RENDERING.md#missing-glyphs). Check symbols and digits at high zoom in any PDF exported by the original application.
- On sample D16, Writer crops 23.9 points from the photo on page 10. Auto and Visual refuse that file. In Editable, five of 75 items start one page early. If placement matters, consider a separate PDF after confirming completeness in the original application.
- [100-page results](PHASE-05.md) apply only to the tested files. Two OCR discrepancies among 1,200 measurements cannot establish print quality. [Physical printing](PRINT-CHECK.md) and [electronic signatures](IMZA-DENEMESI.md) remain unverified. Udfora neither signs documents nor copies existing signatures.
- The HEIC/HEIF decoder is absent from the packages and disabled by default in source. macOS development continues. The Mac download and full vendor archive require a review of the rights to redistribute Apple component source.

[GPL-3.0-or-later](../LICENSE) · [Matching Linux and Windows source](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-windows-source.tar.gz) · [Third-party notices](../THIRD-PARTY-NOTICES.md). Use this scoped archive for the offline build dependencies. Share only synthetic examples in issue reports.
