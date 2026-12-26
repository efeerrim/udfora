# Udfora Faz 04 · 26 Aralık 2026

**Özel deneme sürümü.** Linux x64 üzerinde sentetik belgelerle kullanıldı. Kurucular imzasız. Bir UDF'nin yapısal denetimden geçmesi, kaynakla görsel eşitliğini veya imzalanmış dosyanın kabul edileceğini kanıtlamaz. İlk deneme için [Türkçe](USAGE-TR.md) ve [İngilizce](USAGE-EN.md) rehberler hazır.

Bu çalışma [Faz 03 denetimindeki](PHASE-03-AUDIT.md) 196 dönüşüm denemesini, 664 karşılaştırma sayfasını ve 1.130 editör kaydını temel aldı. Yeni ölçümler değişen davranışlarla sınırlı. Aşağıdaki yerel kanıt yolları Git dışında tutulan `.local-fixtures/phase04/` dizinine göre verildi.

## Belge bütünlüğü

**D16 bilirkişi raporu.** UYAP Doküman Editörü 5.4.20'de 7,5 pt ve 8,0 pt kesirli XML değerleri, 12 pt kontrolü ile aynı satırları verdi. Tam sayı 8 pt ile ilk sayfadaki 33 satır 21'e indi. Kaynakta 20 satır var. Kesirli boyut modelde tutuluyor. Yazıcı yukarı yuvarlamayı bildiriyor. Editörün genişlettiği uzun, başlıklı ve sabit ızgaralı tablolarda yalnız uygun hücrelerin sağ girintisine genişleme payı eklendi.

- Önceki sekiz gecikme düzeldi. Kaynak sayfasında başlayan kalem sayısı 67'den 70'e çıktı. 036, 052, 053, 068 ve 069 bir sayfa erken başlıyor. 75 tutar ve 225 açıklama satırı görüldü.
- Kaynağın geçici kontrol kopyasında başlık tekrarı kaldırıldığında 15 kalem erkene geldi. Beşinin de bu grupta olması başlık tekrarının etkisini destekliyor. İki başlık UDF'de işaretli olmasına rağmen editör bunları sonraki sayfalarda göstermedi. Kök nedenin tamamı buna bağlanamaz.
- Kaynak Writer baskısı 16, düzenlenebilir UDF 14 sayfa. Kaynaktaki başlık, büyük fotoğraf ve açıklama üç sayfaya yayılıyor. Tam fotoğraf UDF'nin tek yönelimli sayfasına sığdığında üçü bir sayfada kalıyor. Dipnotu sona taşıma ve sütunların düzleştirilmesi hâlâ Udfora'nın kısıtları. Bu belge sayfa eşitliği için onaylanmadı.
- **Otomatik dönüşüm duruyor.** Ara PDF'nin 10. sayfasında fotoğrafın altından yaklaşık 23,9 pt eksik. DOCX'in satır içi görsel çerçevesi bölümün baskı alanını aştığında ara baskıdaki kırpma denetleniyor. Bu örnekte normal Görsel Koruma ve öneri de reddedildi. Yalnız açıkça istenen görsel inceleme kopyası eksik olarak işaretlenip çıkış kodu 3 ile kaydedilebiliyor. Elle seçilen Düzenlenebilir mod korunuyor. `docx/README.md`, `docx/kalem.tsv`, `docx/guard-final/results.tsv`.

**D100 ve P100 laboratuvar raporları.** İki kaynaktan otomatik üretilen 5.236.953 baytlık UDF aynı. 96 DPI'da yalnız tam beyaz satırlardan ayrılan bantların içindeki renkler kayıpsız saklanıyor. 100 sayfa yeniden birleştirildiğinde aynı çözünürlükteki tam renkli raster ile piksel farkı sıfır. Bu karşılaştırma editörün sayfa yerleşimini içermez. Editörde ayrıca sayfa başlıkları, altbilgiler ve 1.200 ölçüm kontrol edildi.

| DPI | 300 DPI kâğıt benzetiminde doğru OCR / 1.200 | Tam sayfa RGB ile 100 sayfalık deneme |
| --- | ---: | --- |
| 72 | 1.097 | Eski tam RGB denemesinde yığın yetmedi. Faz 03 paletli kopyası açıldı. |
| 96 | 1.198 | Tam RGB yığına sığmadı. Faz 04 kayıpsız bantlarla 100/100 sayfa açıldı. |
| 120 | 1.192 | Tam RGB yığına sığmadı. Bantlar da 80 MiB hedefini geçti. |
| 150 | 1.200 | Tam RGB yığına sığmadı. |
| 200 | 1.198 | Toplam görsel sınırında durdu. Tam belge editörde açılmadı. |
| 300 | 1.197 | Toplam görsel sınırında durdu. Tam belge editörde açılmadı. |

Her DPI'da küçük yazı, ondalık nokta, grafik ve tablo çizgileri ayrı örneklerde ölçüldü. Fiziksel baskı yapılmadı. Ekran OCR sonucu 1.033'ten 1.103'e çıktı. Ekranda nokta kontrastı 0,498'den 0,451'e indi. OCR tek başına yeterli değildi. Bağımsız PDF çiziminden UDF'ye ve UDF'den editör ekranına yapılan iki ayrı şablon karşılaştırmasında 1.200/1.200 değer eşleşti. Bu yöntem bilinen sentetik değerleri ayırt eder. Yeni belgeler için bir doğruluk garantisi vermez.

Editörün 200 MiB Java yığınında tahmini görüntü yükü 51,74 MiB. Yüz sayfanın sırası ve kenarları denetlendi. 99 gerçek kesmeye ek olarak beyaz bölgelerde görünen mavi “Sayfa Sonu” etiketleri 45'ten 85'e çıktı. [Önceki XRender kontrolü](PHASE-03-AUDIT.md) bu davranışı Linux'taki editör çizimine bağlıyor. Sistem veya editör ayarı değiştirilmedi. Sayfaya göre karışık çözünürlük, kayıplı fotoğraf sıkıştırması ve alternatif PDF motoru bu sürüme alınmadı. Kesin DPI isteği korunur veya güvenli sınırda reddedilir.

| İş | Ortanca süre | En yüksek ölçülen RSS |
| --- | ---: | ---: |
| PDF otomatik, 3 çalışma | 3,019 sn | 76,50 MiB |
| DOCX otomatik, LibreOffice dahil 3 çalışma | 9,461 sn | 440,98 MiB |
| Editörün ilk sayfayı çizmesi, 4 oturum | 24,98 sn | 359,55 MiB |

Süreler paylaşılan Linux makinesindeki gözlemlerdir. Dönüşümde süreç ağacının örneklenmiş RSS değerleri kullanıldı. Editörün işletim sistemi belleği Java yığınından daha büyük olabilir. Ölçümler ve yöntem `dpi/README.md`, `dpi/METHOD.md`, `dpi/quality.tsv`, `dpi/exact.tsv`, `dpi/open.tsv` ve `dpi/conversion.tsv` içinde.

**Diğer sınırlar.** Hücre dolgusu ve çift çizgi görünümünün, tekrar eden tablo başlıklarının, karma yönelimin ve karmaşık matematiğin önemli olduğu belgelerde görsel sonucu özgün belgeyle karşılaştırın. Düzenlenebilir PDF aktarımı tablo hücrelerini yeniden kurmaz. Kaynak baskıda içerik zaten eksikse görsel çıktı güvenli bir çözüm olmayabilir. [UDF bulguları](UDF-SPECIFICATION.md) ve [yerel çizim kontrolleri](LOCAL-RENDERING.md) kapsamı açıklar.

## Platform kanıtı

“Yerel” aynı işletim sistemi ve işlemci üzerinde çalıştırmayı ifade eder. “Çapraz” başka bir ana makinede bağlanmış çalıştırılabilir dosyadır. “Kontrol” derleyici ve Clippy denetimidir. Tablodaki e-imza sütunu gerçek imzalama ve sonrasındaki doğrulamayı kapsar.

| Hedef | Teknik yol | Çapraz bağlantı | Yerel derleme | Yerel uygulama | Gerçek menü | Kurma ve kaldırma | UYAP 5.4.20 | E-imza |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Linux x64 | GNU | Yerel | Evet | X11 ve Wayland | 5 yönetici | Yalıtılmış kullanıcı ve dpkg | Seçili belgeler | Bekliyor |
| Linux ARM64 | GNU | Evet | Bekliyor | Yalnız QEMU | Bekliyor | Paket içeriği denetlendi | Bekliyor | Bekliyor |
| Windows x64 | GNU | Evet | Bekliyor | Yalnız Wine | Bekliyor | Wine, menüsüz kurulum | Bekliyor | Bekliyor |
| Windows ARM64 | GNU LLVM ve MSVC | GNU LLVM evet, MSVC kontrol | Bekliyor | Bekliyor | Bekliyor | Paket içeriği denetlendi | Bekliyor | Bekliyor |
| macOS Apple Silicon | Darwin | Kontrol | Bekliyor | Bekliyor | Bekliyor | Bekliyor | Bekliyor | Bekliyor |
| macOS Intel | Darwin | Kontrol | Bekliyor | Bekliyor | Bekliyor | Bekliyor | Bekliyor | Bekliyor |

- [Linux](LINUX.md) için DEB ve kullanıcı arşivi var. X11 üzerinde Dolphin, Nautilus, Nemo, Thunar ve Caja denendi. İç içe Weston oturumunda ilk dört yönetici Wayland, Caja XWayland kullandı. 21 işlemde 38 UDF doğrulandı, 20 teslim denetimli bir alıcıya yapıldı. Ek bir Nautilus denemesinde masaüstü uygulaması kapalıyken Türkçe adlı DOCX'ten oluşturulan UDF gerçek editörde açıldı. DEB kaldırılmadan önce kullanıcı komutlarını Ayarlar'dan kaldırın.
- [Windows](../packaging/windows/README.md) için kullanıcı başına NSIS ve taşınabilir ZIP var. Wine'da x64 kurulum, yeniden kurulum, kaldırma ve eksik PowerShell işlemini geri alma denendi. İki dilde 20 uzantının 40'ar komutu dışa aktarılıp yalıtılmış kayıt defterinde okundu ve kaldırıldı. Bu kontrolde Explorer çalıştırılmadı. Windows 11'de klasik **Daha fazla seçenek göster** yolu hedefleniyor. İlk menüdeki imzalı IExplorerCommand uzantısı hazır değil.
- [macOS](../packaging/macos/README.md) için Finder Hızlı Eylemleri ve yerel .app/DMG derleme betikleri var. Özellik listeleri Linux'ta ayrıştırıldı. Gerçek Mac, SDK, Gatekeeper, imzalama ve noter onayı denemeleri yapılmadı. Kurulabilir Mac paketi yok.
- Windows x64 ve Linux ARM64 öykünmelerinde D16 Düzenlenebilir, P100 Otomatik ve iki küçük örneğin UDF'leri Linux x64 referanslarıyla bayt bayt aynıydı. İki Iced uygulaması da aynı iki küçük örneği kaydetti. Wine denemesi başlatılmış bir WoW64 profili ve salt okunur sistem yazı tipleri gerektirdi. Yerel kayıtlar `platform/emulated/`, `platform/cross/`, `platform/linux/` ve `platform/nautilus-uyap/` dizinlerinde.
- [Yerel platform deneme adımları](PLATFORM-INTEGRATION.md) her hedefte ayrıca uygulanmalı. [CI tanımı](../.github/workflows/ci.yml) altı hedef içeriyor. GitHub Actions çalıştırılmadı. macOS bağımlılığı `block 0.1.6` için ileriki Rust sürümlerini etkileyen uyarı var. `metal` ve `wgpu-hal` üzerinden geliyor.

## Arayüz, gizlilik ve imza

[Iced arayüzü](DESIGN.md) ayarları, açık ve koyu sistem temasının canlı değişimi, Türkçe ve İngilizce, klavye, X11 sürükle bırak, küçük pencere ve 2× ölçek ile sınandı. Yerel Wayland oturumunda [Iced 0.14 dosya bırakma olayı](https://docs.rs/iced/0.14.0/iced/window/enum.Event.html#variant.FileDropped) kullanılamıyor. Belge ekleme düğmesi kullanılabilir. Fiziksel Retina, monitör geçişleri ve ekran okuyucu deneyimi açık. Denetim bulguları ve kaynak satırları `ui/REVIEW.md` içinde.

Dosya yöneticisinde Otomatik mod kullanılır. Eksik çıktı kaydedilmez. Dosya oluşumu ve açma sonuçları ayrı bildirilir. Görüntüleyiciye teslim, kullanıcının dosyayı gördüğünü kanıtlamaz. Uygulama sistemin UDF ilişkilendirmesini değiştirmez. [Çizim yalıtımı](LOCAL-RENDERING.md) makineye bağlıdır. Windows, macOS ve bazı Linux kurulumlarında ağ engeli çekirdek düzeyinde garanti edilemez. Windows iş nesnesi süreç başlatıldıktan sonra bağlanır. Alt süreçlerin tamamı için kesintisiz bir kota garantisi yoktur. Altı sentetik Linux dönüşümünde IP bağlantısı veya veri gönderimi, geçici kalıntı ve kaynak değişikliği saptanmadı. `security/sockets.tsv` bu örneklerle sınırlıdır.

[İmza prosedürü](SIGNING.md) için ağsız Linux oturumunda üç UDF açıldı, farklı kaydedildi, yeniden açıldı ve imzalama komutundan kart denetimine ulaşıldı. Metin, resim özetleri, boyutlar ve sayfa kesmeleri yeniden kayıtla karşılaştırıldı. Kart, PIN, özel anahtar veya kimlik bilgisi kullanılmadı. İmzalanmış dosyanın bütünlüğü ve UYAP kabulü bekliyor. Çevrimdışı paket `sign/Udfora-UYAP-test.zip`, sonuçlar `sign/verification.tsv` içinde.

## Lisans ve sınamalar

Hak sahibinin beyanıyla Udfora'ya ait çalışma **GPL-3.0-or-later** kapsamına alındı. [Önceki Apache metni](../LICENSES/Apache-2.0.txt) ve [üçüncü taraf bildirimleri](../THIRD-PARTY-NOTICES.md) korundu. Kilitli ağda dokuz çalışma alanı paketi, 26 doğrudan ve 497 dolaylı harici sürüm var. 32 hedef, ikili ve özellik birleşimi incelendi. 22 paketteki 25 kayıt, özellikle simge fontu, Apple bağları ve Wayland kaynakları, dağıtım öncesi ayrıca değerlendirilmeli. [Kaynak sağlama](LICENSING.md) ve [codec patent incelemesi](DEPENDENCIES.md) ayrı işlerdir. Özel ikili paketler HEIC/HEIF çözümleyicisini içermiyor. Kaynakta 17, paketlerde koşullu yollar dahil 16 biçim ailesi bulunuyor. `licenses/assembly/` ve `licenses/package-final/dependencies/REVIEW.tsv` son envanteri içerir.

[FAST, FULL ve EXTENDED](TESTING.md) komutları ayrı çalışır. Ubuntu 24.04 x64 üzerinde 462 önceki testin tamamı ve 44 yeni test geçti. Dört bildirim testi ve alternatif özelliklerle 69 çalıştırma daha yapıldı. Toplam 579 başarılı çalıştırma var. İki yardımcı süreç testi üst testlerden çağrılıyor. Biçim, Clippy, kabuk, iş akışı, lisans ve güvenlik duyurusu kontrolleri geçti. cargo-deny aynı kütüphanenin farklı sürümleri için 41 uyarı verdi. Rust 1.92.0 ile dokuz pakette tüm hedefler kontrol edildi. Tam testlerin araç zinciri Rust 1.100.1 idi. `checks/full3/`, `checks/counts.tsv` ve `checks/names-added.txt` ile denetlenebilir.
