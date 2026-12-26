# Udfora

**[English](README.md) · [İlk dönüşüm](docs/USAGE-TR.md) · [Kurulum](docs/PLATFORM-INTEGRATION.md) · [Sürüm notları](docs/RELEASE-NOTES.md)**

Udfora, belgeleri bilgisayarınızda UYAP'ın imzasız `.udf` biçimine dönüştürür. Dosya yöneticisinde bir veya birkaç belgeyi seçip **UDF'ye dönüştür** komutunu kullanın. Çıktı özgün dosyanın yanına kaydedilir. Aynı adlı bir UDF varsa korunur.

Iced masaüstü uygulaması, komut satırı ve dosya yöneticisi aynı Rust motorunu kullanır. Dönüşüm çevrimdışı çalışır. Hesap, telemetri veya sürekli çalışan hizmet yoktur.

**v0.1.0-beta.1** yerel deneme sürümüdür. Henüz yayımlanmadı ve paketlerde yayıncı imzası yoktur. Önce sentetik bir örnek deneyin. İşletim sistemi kurulumu engellerse güvenlik ayarlarını değiştirmeyin. Gerçek işlem öncesinde yeni belgeyi resmî UYAP Doküman Editörü'nde açıp kaynakla karşılaştırın. Udfora elektronik imza atmaz, var olan imzaları taşımaz.

## Kurulum ve sağ tık

| Sistem | Nereden başlamalı |
| --- | --- |
| [Linux](docs/LINUX.md) | Fedora'da RPM, Ubuntu, Debian veya Mint'te DEB paketini açın. **Ayarlar → Sağ tıklama menüsü** bölümünden komutları ekleyin. Kullanıcıya özel arşiv de var. Dolphin, Nautilus, Nemo, Thunar ve Caja desteklenir. |
| [Windows](packaging/windows/README.md) | Kullanıcı kurucusu veya taşınabilir ZIP. Windows 11'de **Daha fazla seçenek göster** menüsüne bakın. Gerçek cihaz doğrulaması bekleniyor. |
| [macOS](packaging/macos/README.md) | Universal DMG, Apple Silicon ve Intel uygulamalarını içerir. Apple Silicon ve Automator işlemleri sınandı. Intel ve kişisel Finder menüsü doğrulanmadı. Gatekeeper imzasız paketi reddetti. |

Kurulumdan sonra gerekirse **Ayarlar** bölümünden sağ tıklama komutlarını açın. İlk deneme için [sentetik belge ve imza kontrolünü](docs/IMZA-DENEMESI.md) kullanın.

Ana pencere kapalıyken sağ tık işlemi **Otomatik** çalışır. **UDF'ye dönüştür ve aç**, kaydedilen belgeyi seçili UDF uygulamasına iletir. Görüntüleyici açılmazsa UDF klasörde kalır. **Birlikte Aç** ile görüntüleyici seçebilirsiniz.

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
| HEIC, HEIF | — | İsteğe bağlı `heic` | Tek durağan HEVC fotoğrafı. Deneme paketlerinde kapalı. |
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
