<img align="right" width="82" height="82" src="packaging/assets/udfora.png" alt="">

# Udfora

**[v0.1.0-beta.1 indir](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.1) · [İlk dönüşüm](docs/USAGE-TR.md) · [English](README.md) · [GPL-3.0-or-later](LICENSE)**

Belgelerinizi kendi bilgisayarınızda UYAP'ın imzasız `.udf` biçimine dönüştürün. Bir veya daha fazla dosyaya sağ tıklayın, **UDF'ye dönüştür** komutunu seçin. Çıktılar kaynak belgelerin yanında oluşur. Ana pencereyi açık tutmanız gerekmez.

- **Çevrimdışı çalışır.** Hesap, telemetri, buluta yükleme ve kalıcı arka plan hizmeti yoktur.
- **16 kaynak ailesini destekler.** Otomatik mod önce düzenlenebilirliği değerlendirir. Karmaşık belgelerde sayfaları görüntü olarak saklayabilir. Gerekli kontroller geçmezse işlem durur.
- **Rust ve native Iced.** Masaüstü, komut satırı ve dosya yöneticileri aynı motoru kullanır. Udfora yazmadan önce arşivi, XML yapısını, metin konumlarını ve belge modelini denetler. Özgün dosyayı değiştirmez.

> [!IMPORTANT]
> Udfora bağımsız bir açık kaynak projesidir. Adalet Bakanlığının veya UYAP'ın resmî ürünü değildir. Resmî sertifikası yoktur. **İmzalamadan veya sisteme yüklemeden önce** çıktıyı resmî UYAP Doküman Editörü'nde açıp her sayfayı, tutarı, tabloyu ve görseli kaynakla karşılaştırın. Udfora imza atmaz, mevcut imzaları taşımaz. Fiziksel e-imza uyumluluğu henüz doğrulanmadı.

## Kurulum ve sağ tık

Paketlerin tamamı **imzasızdır**. Deneysel hedeflerde gerçek cihaz testi bekleniyor. Güvenlik korumalarını kapatmayın. İlk denemede sentetik bir örnek kullanın. [Kurulum yönergesi](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/INSTALL.txt) · [SHA-256 özetleri](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/SHA256SUMS) · [Sürüm notları](docs/RELEASE-NOTES.md)

| Sistem | Paket | x64 | ARM64 |
| --- | --- | --- | --- |
| Ubuntu, Debian, Mint | DEB | [amd64](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.deb) | [arm64](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-arm64.deb) · Deneysel |
| Fedora | RPM | [x86_64](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-x86_64.rpm) | [aarch64](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-aarch64.rpm) · Deneysel |
| Linux | Kullanıcı arşivi | [tar.gz](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.tar.gz) | [tar.gz](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-arm64.tar.gz) · Deneysel |
| Windows 10 / 11 | Kurucu | [EXE](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-x86_64-setup-unsigned.exe) · Deneysel | [EXE](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-aarch64-setup-unsigned.exe) · Deneysel |
| Windows 10 / 11 | Taşınabilir | [ZIP](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-x86_64-portable-unsigned.zip) · Deneysel | [ZIP](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-aarch64-portable-unsigned.zip) · Deneysel |

- [Linux](docs/LINUX.md) · Dağıtımınıza uygun paketi açıp **Ayarlar → Sağ tıklama menüsü** bölümünden komutları ekleyin. Kullanıcı arşivinde kurulum betiği bunu gerçekleştirir. Dolphin, Nautilus, Nemo, Thunar ve Caja için ayrı menüler var.
- [Windows](packaging/windows/README.md) · Kullanıcı kurucusunu çalıştırın veya ZIP'in tamamını çıkarıp `udfora-desktop.exe` dosyasını açın. Windows 11'de **Daha fazla seçenek göster** menüsüne bakın.
- [macOS](packaging/macos/README.md) · Kaynak kodu desteği sürüyor. [Dağıtım hakkı incelemesi](docs/LICENSING.md#sdk-derived-files) nedeniyle bu sürümde DMG sunulmuyor.

**UDF'ye dönüştür ve aç**, denetlenen çıktıyı seçili görüntüleyiciye iletir. Görüntüleyici açılmazsa UDF klasörde kalır. **Birlikte Aç** ile görüntüleyici seçebilirsiniz. Aynı adlı mevcut dosyalar varsayılan olarak korunur. Bazı Office belgelerinde sayfa düzeni için yerel [LibreOffice](docs/LOCAL-RENDERING.md) gerekir.

[Çevrimdışı bağımlılıklarıyla eşleşen Linux ve Windows kaynak arşivi](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-windows-source.tar.gz) · [Derleme](docs/DISTRIBUTION.md#offline-reconstruction) · [Üçüncü taraf bildirimleri](THIRD-PARTY-NOTICES.md)

Uygulama içinde **Ctrl+O** ile dosya seçin, **Ctrl+Enter** ile dönüştürün. macOS'ta Command tuşunu kullanın. Yerel Wayland oturumlarında dosya seçiciyi tercih edin. **Ayarlar** dil, tema, çıktı klasörü, kuyruk ve yerel bileşen durumunu gösterir.

## Dönüşüm biçimi

- **Otomatik** önce içeriği düzenlenebilir biçimde korumayı dener. Sayfa düzeni riskliyse görsel çıktıyı değerlendirir. Güvenilir aday oluşmazsa dosya yazmaz.
- **Düzenlenebilir** metni ve desteklenen tablo yapılarını korur. Satır sonları ve sayfa numaraları değişebilir.
- **Görsel Koruma** sayfaları görüntü olarak saklar. Metin düzenlenemez ve aranamaz. Uzun belgelerde çözünürlük bellek sınırlarına göre ayarlanabilir.

Açıkça seçtiğiniz dönüşüm biçimi kendiliğinden değiştirilmez. Önizleme yalnız yerel bir tahmindir. Özellikle tam sayfa fotoğraflarda kaynak uygulamanın baskı önizlemesini kontrol edin. Üstbilgi veya altbilgi resmi kesebilir.

## Biçimler ve sınırlar

| Kaynak | Düzenlenebilir | Görsel koruma | Kontrol edin |
| --- | --- | --- | --- |
| DOCX, ODT, RTF, HTML | Dahili | LibreOffice | Kayan nesneler, başlıklar, tablolar, denklemler ve fontlar |
| DOC, XLS | LibreOffice | LibreOffice | İçe aktarma ve kayıtlı alan değerleri |
| XLSX, ODS | Dahili | LibreOffice | Tutarlar, ayırıcılar, formül sonuçları ve baskı alanı |
| PDF | Metin katmanı | Dahili | OCR ve tablo hücresi çıkarımı yok. Örtüşen metin, belirsiz sıra ve formlar engel olabilir. |
| TXT | Dahili | — | Sabit bir sayfa düzeni yok. |
| PNG, JPEG, TIFF, BMP, WebP | — | Dahili | Durağan görseller ve çok sayfalı TIFF. Boyutu ve yönü inceleyin. |
| HEIC, HEIF | — | İsteğe bağlı `heic` | Tek durağan HEVC fotoğrafı. Beta paketlerinde kapalı. |
| Apple Pages | — | Gömülü PDF | Önizleme eski veya eksik olabilir. Yalnız açıkça seçilen Görsel Koruma ile denenebilir. |

Varsayılan derlemede ve beta paketlerinde koşullu yollar dahil 16 kaynak ailesi var. Tam kaynak ağacında `--features heic` ile 17. aileyi etkinleştirmeden önce [kodek koşullarını](docs/DEPENDENCIES.md#5-heic-distribution) inceleyin. [LibreOffice](docs/LOCAL-RENDERING.md) gereken belgelerde geçici profil kullanılır. Udfora eksik bileşeni indirmez. [Belge denetimi](docs/PHASE-03-AUDIT.md), [güncel sınırlar](docs/PHASE-05.md), [baskı](docs/PRINT-CHECK.md) ve [e-imza](docs/IMZA-DENEMESI.md) yordamlarını inceleyin.

## Geliştiriciler için

Rust 1.92 veya üstünü ve [sistem bağımlılıklarını](.github/workflows/ci.yml) hazırlayın. İlk satır geliştirme makinesinde bağımlılıkları önbelleğe alır. Çevrimdışı kaynak paketinde bu adımı atlayın.

```sh
cargo fetch --locked
cargo build --frozen --release --no-default-features -p udfora-cli -p udfora-desktop
./target/release/udfora-desktop
./target/release/udfora --lang tr formats
./target/release/udfora --lang tr convert -- belge.docx
./target/release/udfora --lang tr validate belge.udf
```

Windows için `.exe` uzantısını ekleyin. Yalnız komut satırı için `-p udfora-cli` yeterlidir. `--allow-degraded` yalnız elle seçilen modda inceleme kopyasına izin verebilir. Güvenlik ve yapı hataları her durumda yazmayı engeller.

[Mimari](docs/ARCHITECTURE.md) · [UDF biçimi](docs/UDF-SPECIFICATION.md) · [Katkı rehberi](CONTRIBUTING.md) · [Testler](docs/TESTING.md) · [Güvenlik](SECURITY.md) · [Paket hazırlığı](docs/DISTRIBUTION.md)

## Lisans

Udfora'nın özgün kod ve tasarımı [GNU GPL sürüm 3 veya sonrası](LICENSE) kapsamındadır. Garanti verilmez. [Telif bilgilerini](NOTICE) ve [üçüncü taraf bildirimlerini](THIRD-PARTY-NOTICES.md) koruyun. İkili dağıtımından önce [karşılık gelen kaynak ve lisans koşullarını](docs/LICENSING.md) değerlendirin. Önceki Apache 2.0 kopyalarının ve diğer bileşenlerin hakları devam eder.
