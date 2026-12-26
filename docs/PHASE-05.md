# Faz 05 · Cihaz ve dağıtım durumu

26 Aralık 2026 · Udfora 0.1.0 · **Özel deneme**. Yayın, imza, commit, merge veya push yapılmadı. [Kullanım](USAGE-TR.md) · [English](USAGE-EN.md) · [Dağıtım yordamı](DISTRIBUTION.md)

Bu rapor 0.1.0 derlemesinin tarihsel kaydıdır. Sonraki paket ve lisans kararları için [beta sürüm notlarına](RELEASE-NOTES.md) bakın.

## 1. Önemli değişiklikler

- DOCX'te kaynak kenarlarına sığan bir fotoğrafın altbilgi nedeniyle baskıda kesilebildiğini gösterdik. Udfora satır içi görsel içeren belgelerde ara PDF'yi de denetliyor. Doğrulanamayan otomatik çıktı kaydedilmiyor.
- Canlı Linux menüleri kaldırılırken dosya yöneticilerinin izlediği dizinler korunuyor. Aynı adla mevcut UDF varsa hata mesajı kullanıcıya başka bir klasör öneriyor. Yavaş dosya türü sorgularında ikinci bir açma isteği oluşturulmadan iki sorgu aynı altı saniyeyi paylaşıyor. İletimden hemen önce dosya içeriği tekrar kontrol ediliyor.
- RPM, universal DMG, iki Windows mimarisi ve çevrimdışı doğrulama paketleri hazırlandı. Derleme yolları, lisans dosyası izinleri, özetler ve hedef mimariler denetlendi.

## 2. GPL ve dağıtımı bekleten kayıtlar

Udfora **GPL-3.0-or-later**. [25 kayıt, 22 paket](../LICENSES/third-party/ASSESSMENT.tsv) tek tek değerlendirildi. Zorunlu, açık bir sürüm uyuşmazlığı saptanmadı. İki Linux kaydında kaynak sunma ve yerel değişiklikle yeniden derleme yolu denendi. **20 pakette 23 kayıt açık.** [İnceleme](LICENSING.md) ve [korunan bildirimler](../THIRD-PARTY-NOTICES.md) dağıtım öncesi karara temel sağlar.

| Konu | Kayıt | Dağıtım öncesi gerekli kanıt |
| --- | ---: | --- |
| block, dispatch, malloc_buf | 6 | Eski MIT sürümlerinin telif atfı veya hak değerlendirmesi |
| objc2 ve ilişkili Apple bağları | 16 | Üretilmiş kaynakların ve önceki katkıların dağıtım yetkisi. Altı paket yalnız tüm hedeflerin kaynak arşivinde. |
| Iced-Icons | 1 | Birleşik fontun OFL ile dağıtım izni. Yedi şeklin kökeni eşleşti. |
| sctk-adwaita ve Plasma blur protokolü | 2 | MPL ve LGPL bildirimlerini, değiştirilebilir kaynakları ve yeniden bağlama olanaklarını aynı dağıtımda koruma |

Test ikililerinde HEIC/HEIF kapalı. Tam kaynak arşivinde isteğe bağlı kod ve örnekler var. [HEVC patent kapsamı](DISTRIBUTION.md#5-remaining-decisions) ayrıca değerlendirilmelidir. Dış dağıtımdan önce ilgili sürümün kaynaklarını eşdeğer erişimle sunmak, kurucu ve araç zinciri haklarını doğrulamak gerekir. Depodaki proje dosyalarıyla tüm bağımlılıkları içeren arşivin dağıtım kapsamları farklıdır.

## 3. Gerçek platform durumu

| Platform | Çalışan ve ölçülen | Açık kalan |
| --- | --- | --- |
| macOS 27.3 Apple Silicon | Yerel Rust derlemesi, Iced penceresi, 2× ekran, LibreOffice algılama, Otomatik ve görsel dönüşüm, geçici kurulum ve kaldırma. Automator çoklu işlem TR ve EN. | Kişisel Finder menüsüne kayıt ve tıklama, canlı sistem teması değişimi ve UYAP ilişkisi. Gatekeeper imzasız adayı reddetti. |
| macOS Intel | Mac'te x86_64 derlemesi ve evrensel imajdaki iki bölümün bayt kontrolü | Intel çalıştırması yapılmadı. |
| Windows 10 ve 11 x64, ARM64 | GNU x64 ve GNU LLVM ARM64 çapraz derlemeleri, PE ve kaynak denetimi, iki kez aynı paket özetleri | Fiziksel cihaz, Explorer, kurulum, uzun yollar ve UYAP bekliyor. Klasik menü hazır. Windows 11 modern menü işleyicisi yok. |
| Ubuntu 24.04 x64 | Yerel CLI, Iced, DEB ve kullanıcı paketi. X11 ve iç içe GNOME Wayland, çoklu seçim. Güncel DEB komutu gerçek UYAP 5.4.20'de iki imzasız dosya açtı. | Yerel Wayland sürükle bırak ve AT-SPI ana pencere erişimi çalışmadı. Ctrl+O ve menü çalıştı. |
| Fedora 45 ve Debian 13.8 x64 | Yalıtılmış kullanıcı alanlarında ve sanal makinelerde kurulum, yeniden kurulum ve kaldırma. Dolphin 26.08.2 ve Debian'da Iced penceresi. | Tam fiziksel KDE/GNOME, Fedora Wayland ve dağıtım imzası. Minimal oturumlarda masaüstü bildirimi her zaman görünmedi. |
| Mint 22.3 bileşenleri | Ubuntu üzerinde ayrı Nemo 6.6.3 oturumu, çoklu eylem, çakışma ve sekiz kaldırma | Tam Mint sistemi denenmedi. |
| Linux ARM64 | Çapraz derleme, üç paket ve QEMU altında CLI ile iki değer kontrolü | Gerçek cihaz, grafik arayüz ve kurulum |

İki Mac denemesinde yalnız geçici profil kullanıldı. Klasörler kaldırıldı, imajlar ayrıldı ve SSH kapatıldı. Teste ait süreç kalmadı. Son oturumda simülatör ve caffeinate sayıları ayrı ayrı 0'dan 1'e çıktı. Bu süreçleri test başlatmadı, ikisine de müdahale edilmedi.

## 4. Paketler

[Linux](LINUX.md) için x64 ve ARM64 DEB, RPM ve kullanıcı arşivi, [Windows](../packaging/windows/DEVICE-CHECK.md) için x64 ve ARM64 EXE ve ZIP, [macOS](../packaging/macos/README.md) için evrensel APP içeren DMG var. Yayıncı imzası yok. Mac paketi son Linux açma ve menü değişikliklerinden, ortak dosya çakışması mesajından önce derlendi. Dönüşüm motoru aynı. Bu DMG için doğrulanmış kaynak kendi dizininde ayrıca saklanıyor.

[Tekrarlanabilir derleme](DISTRIBUTION.md#reproducing-the-private-linux-x64-binaries) denemesinde bağımlılık dizinini eşleştirdikten sonra Linux x64 CLI ve Iced ikililerinin özetleri de eşleşti. DEB kurulu boyutu diske göre 4 KiB değişiyordu. Artık her dosyanın boyutu ayrı hesaplanıyor. Her iki mimaride DEB, RPM ve kullanıcı arşivi aynı ikililerden ikinci kez paketlenince bire bir eşleşti.

## 5. Belge doğruluğu

**D16.** LibreOffice Writer 24.2 özgün fotoğrafın altından 23,9 pt kesti. Altbilgisiz kontrolde 15,4 pt, kenarlara sığan 756 × 504 pt kontrolde 7,9 pt kesildi. Eski Udfora bu sonuncuyu kabul ediyordu. Düzeltme Linux ve Mac'te iki kesik örneği reddetti, 744 × 496 pt kontrolünü kabul etti. Microsoft Word'de ölçüm yapılmadı. Açıkça seçilen düzenlenebilir mod korunuyor.

Düzenlenebilir UDF'de fotoğraf baytları korundu. [Önceki resmî editör deneyi](PHASE-04.md) ile aynı UDF'de 16 sayfa 14'e iniyor. 75 tutar korunuyor, 036, 052, 053, 068 ve 069 bir sayfa erken başlıyor. UYAP 5.4.20 devam sayfalarında iki başlık satırını yinelemedi. Writer'da tekrarı kaldırmak bu beşi dahil 15 kalemi erkene taşıdı. Bu gözlem tek başına bütün farkı açıklamıyor. Yapay sayfa sonu eklenmedi. Sayfa düzeni kritikse önce eksiksiz PDF çıktısını kaynak uygulamada kontrol edin.

**D100 ve P100.** Kaynaklarda 1.200 ölçüm eşleşti. Otomatik UDF'ler aynı, 300 banttan oluşturulan 100 sayfa önceki tam 96 DPI RGB referanslarıyla bire bir eşleşti. Kâğıt benzetiminde 22/06 ve 24/03 konumlarındaki 72.8 ve 77.7 mg/dL değerlerini OCR 728 ve 777 okudu. Aynı bölgedeki sonucu bölütleme veya ölçek değiştirdi. Bu iki hata sayının kaynakta değiştiğini göstermiyor. Fiziksel baskı okunabilirliği henüz doğrulanmadı.

## 6. Testler ve kanıtlar

FAST ve son FULL geçti. **510 ana test** içinde önceki 506 testin tamamı ve dört yeni regresyon var. Bildirim örneği ve özellik seçenekleriyle **587 başarılı çalıştırma, sıfır hata**. İki yardımcı test üst testlerce ayrı süreçte çağrıldı. Rustfmt, Clippy, ShellCheck, actionlint ve cargo-deny geçti. Yinelenen bağımlılık sürümlerine ilişkin 41 uyarı var. CI uzaktan çalıştırılmadı.

Hedefli EXTENDED altı UDF için önceki özetlerle eşleşti. Güncel Linux menü betiği, imza kitinin DOCX ve PDF örneklerini gerçek editöre iletti. Aynı boyuttaki pencereyle iki görünür 820 × 922 belge bölgesi önceki görüntülerle aynıydı. GNOME Wayland'da Nautilus menüsünden de iki dosya açıldı. Bildirim görsel dönüşümdeki düzenleme ve arama kaybını gösterdi. Java için ayrı bir Xwayland sunucusu gerekti. Standart oturumda kendiliğinden açılış doğrulanmadı. Son DEB boyut düzeltmesi uygulama dosyalarını değiştirmedi. Paket ve kurulum denetimleri ayrıca çalıştırıldı.

Özel kayıtlar Git dışında `.local-fixtures/phase05/` altında. Başlangıç noktaları `README.md`, `checks/final-results.txt`, `platform/`, `docx/`, `dpi/`, `licenses/` ve `packages/SHA256SUMS`.

## 7. Fiziksel denemeler

[İmzasız örnek ve yedi adım](IMZA-DENEMESI.md), [kör baskı okuması](PRINT-CHECK.md) ve [Windows deneme kartı](../packaging/windows/DEVICE-CHECK.md) hazır. Gerçek imza atılmadı. Sertifika, özel anahtar veya PIN kullanılmadı. Yetkili kullanıcı kendi ortamında imza sonrasındaki geçerliliği ve belge bütünlüğünü ayrı ayrı kontrol etmelidir.

## 8. İlk yayın kararı

**Dağıtım bekliyor.** Hak ve patent değerlendirmesi, tek kaynak sürümünden güncel paketler, güvenilir imzalar, Mac noter onayı, hedef sistemlerdeki açık kontroller ve baskı ile fiziksel imza sonuçları tamamlanmadan bu adayları genel kullanıma sunmayın. Güvenlik ayarlarını gevşetmeyin. Belge bütünlüğü için [bilinen sınırları](USAGE-TR.md) ve [yerel bileşen yalıtımını](LOCAL-RENDERING.md) dikkate alın.
