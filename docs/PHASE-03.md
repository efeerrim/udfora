# Udfora Faz 03 · Dönüşüm ve doğrulama raporu

**25 Aralık 2026 · Udfora 0.1.0 · Linux x86_64 · UYAP Doküman Editörü 5.4.20**

> **Sonraki inceleme.** [Bağımsız dönüşüm denetimi](PHASE-03-AUDIT.md), bu sürümdeki 405 testi ve 461 ekran kaydını yeniden inceliyor. Aşağıdaki bulgular ilk sürüme ait. Güncel davranış ve kalan riskler için denetim raporuna bakın.

**Karar** — Linux geliştirme derlemesi sentetik belgelerle kullanıma ve incelemeye hazır. Resmî başvuru öncesinde her belgenin UYAP’ta kaynakla karşılaştırılması gerekiyor. Özellikle düzenlenebilir belgelerde sayfa sayısı doğru görünse bile metin, tablo ve resimler farklı sayfalara kayabiliyor. Genel dağıtım yapılmadı.

**Son koşu** — 405 test geçti, başarısız test yok. Otomatik modda 17 kaynak biçiminin birer örneği resmî editörde açıldı. 100 sayfalık sentetik PDF tek bir UDF’ye dönüştü ve editörde 100 sayfa olarak açıldı.

[İlk stres denemeleri](EXTREME-FIDELITY-REPORT.md) ile bu rapordaki sonuçlar farklı sürümlere ait. Bu çalışma, önceki bağımsız denetimde belirlenen hataları regresyon testleri ve canlı editör denemeleriyle yeniden ele aldı. Kaynak belgeler için özel hasta kaydı veya gizli dava evrakı kullanılmadı.

## Biçimler ve elde edilen sonuçlar

Aynı 17 girdi iki iş parçacıklı toplu işlemde ve tek tek dönüştürüldü. Kaynakların SHA-256 özetleri değişmedi. İki koşudaki UDF içerikleri bayt düzeyinde aynıydı. Her çıktı ayrıca `validate` denetiminden geçti. Tablo belirli birer örneğin otomatik mod sonucunu ve UYAP durum çubuğunda görülen sayfa sayısını gösterir. PDF ve Pages için birebir aynı UDF’ye ait önceki görüntü kayıtları kullanıldı.

| Girdi | Seçilen mod | UYAP sayfa | Kapsam ve sınır |
| --- | --- | ---: | --- |
| DOCX | Görsel | 2 | Düzenlenebilir metin, tablo, bağlantı ve görsel desteği var. Karmaşık yerleşim değişebilir. |
| DOC | Görsel | 16 | İki mod da yerel LibreOffice gerektirir. OLE2 içinde Word akışı aranır. |
| ODT | Görsel | 3 | Yerel ayrıştırıcı tablo, stil ve resimleri okur. Karmaşık kenarlıklar gözden geçirilmeli. |
| RTF | Düzenlenebilir | 1 | Temel metin ve biçimler taşınır. Etkin içerik kullanılmaz. |
| TXT | Düzenlenebilir | 1 | UTF-8, UTF-16 ve eski Türkçe kodlama yolları var. Sabit sayfa düzeni yok. |
| HTML | Düzenlenebilir | 1 | Görünür metin ve tablo. JavaScript çalışmaz, uzaktaki içerik alınmaz. Tarayıcı yerleşimi garanti edilmez. |
| PDF | Görsel | 10 | Yerel çizim. Düzenlenebilir modda metin katmanı gerekir. OCR yok. |
| XLSX | Görsel | 3 | Kayıtlı sonuçlar, hücre ve biçim aktarımı. Yazdırma alanı ve ölçek denetlenmeli. |
| XLS | Görsel | 3 | İki mod da yerel LibreOffice gerektirir. Makro ve canlı bağlantılar kullanılmaz. |
| ODS | Düzenlenebilir | 3 | Örnekte 2 tablo ve 250 hücre var. Sayfa akışı elektronik tablo uygulamasından farklı olabilir. |
| PNG | Görsel | 1 | Sayfaya oran korunarak yerleştirilir. |
| JPEG | Görsel | 1 | Yön bilgisi dikkate alınır. Kırpma ve ölçek incelenmeli. |
| TIFF | Görsel | 3 | Üç kare üç ayrı sayfa oldu. Tüm TIFF sıkıştırma çeşitleri doğrulanmadı. |
| BMP | Görsel | 1 | Tek bitmap örneği. |
| WebP | Görsel | 1 | Saydam, durağan örnek. Animasyon desteği iddiası yok. |
| HEIC/HEIF | Görsel | 1 | Tek durağan HEVC fotoğrafı. Koleksiyon ve zamanlı diziler reddediliyor. 8 bit RGB’ye dönüştürmede profil ve renk derinliği kontrol edilmeli. |
| Pages | Görsel | 1 | Yalnızca tam PDF önizlemeli sentetik paket. Yerel Pages nesneleri ve yalnız küçük resim içeren paketler desteklenmiyor. |

HEIC denemesinde 1.240 × 1.754 piksellik sentetik sayfayı UDF’den tekrar çıkardık. Bağımsız libheif ve libde265 çözümündeki tüm RGB değerleriyle eşleşti. 0,82 saniye duvar süresi, 0,14 saniye işlemci süresi, 18,1 MiB tepe RSS ve 4 KiB geçici alan ölçüldü. 354.843 baytlık UDF, 26,85 saniyede editörün başlığında göründü. Döndürme, küçük resim, saydamlık ve birden fazla fotoğraf ayrıca motor testlerinde sınandı. Fiziksel telefonlardan alınan tüm HEIF türevleri doğrulanmadı.

Bir biçimin bu tabloda görünmesi tüm alt türlerinin veya iki modun birden görsel olarak doğrulandığı anlamına gelmez. [Mod matrisi](../README.md) ve `udfora formats` gereken yerel bileşenleri gösterir.

## En zor örnekte dört dönüşüm yolu

Aynı sentetik bilirkişi raporunun kaynak PDF’i 16 sayfa. Küçük yazı, dikey ve yatay birleşimler, iç içe ve sayfalar arası tablolar, değişik kenarlıklar, renkli hücreler, fotoğraf, grafik, formül, dipnot, çok sütunlu ve farklı yönelimli bölümler içeriyor.

| Yol | Çıktı | Gözlem |
| --- | --- | --- |
| DOCX düzenlenebilir | 16 sayfa | Model karşılaştırmasında 3.167 Türkçe karakter, 2 tablo, 82 satır, 1.596 kenar ve 5 görsel korunuyor. Dikey birleşim ayrıldığı için 398 hücre 400 oluyor. UYAP’ta satırlar kayıyor, bir sayfa neredeyse boş kalıyor. |
| DOCX görsel | 16 sayfa | LibreOffice’in yeniden sayfalaması özellikle 2–6. sayfalarda fark üretiyor. En düşük benzerlik 4. sayfada 0,761. |
| PDF düzenlenebilir | Normal yazma engellendi | Görsel kaybı var. `--allow-degraded` ile alınan deneme kopyası 27 sayfaya yayıldı ve komut 3 döndürdü. Bu kopya yalnız inceleme içindir. |
| PDF görsel | 16 sayfa | Tüm sayfalar karşılaştırıldı. Ortanca benzerlik 0,982. Yatay sayfaların ölçeği tek genel sayfa düzenine uyarlandı. |

Belgenin onaylı PDF’i varsa ve yerleşim öncelikliyse bu örnekte en yakın sonuç PDF Görsel Koruma yolundan geldi. Metin görüntüye dönüştüğü için UDF içinde aranamaz ve düzenlenemez. 16 dijital sayfanın sonuna bir tarama eklenen denemede düzenlenebilir yazma engellendi. Görsel mod taramayı 17. sayfada korudu.

Ayrı bir 100 sayfalık DOCX’in düzenlenebilir çıktısı UYAP’ta 100 sayfa açıldı. Modelde 100 tablo, 5.200 hücre, 20.800 kenar ve 10 resim sayıldı. Metin sırası ve karakter karşılaştırması geçti. Sayfaların yerleşimi değişti. Bu sayılar model ile yazılmış UDF’nin yeniden okunmasını karşılaştırır. Kaynağın tüm içeriğinin resmî editörde aynı göründüğünü kanıtlamaz.

11 kamuya açık örneğin düzenlenebilir mod denemesinde 9 dosya yazıldı. PDF.js örneği için görsel kaybı ve belirsiz karakter kodlaması, Apache POI 59058 için 29 özel kullanım karakteri yazmayı engelledi. Bu karakterlere tahminle anlam atanmadı. Bu 11 belgenin güncel denemesi motor düzeyindeydi.

## Kaynak kullanımı ve resmî editör

Değerler paylaşılan, yük altındaki Linux makinesinde optimize derlemeyle birer kez ölçüldü. v10, 30 sayfalık laboratuvar raporunun ilk 10 sayfasıdır. Kaynaktaki başlık bu nedenle 30 sayfa yazar. Süreler saniye. CPU, GNU time ile ölçülen kullanıcı ve sistem sürelerinin toplamı. RSS tek bir süreç için kaydedilen en yüksek değer. LibreOffice ve alt süreçlerin eşzamanlı toplam belleği bu ölçümden belirlenemez. Geçici alan yaklaşık 100 ms aralıkla örneklendi. Boş dizin 4 KiB tutuyor. Kısa tepe değerleri kaçabilir. Pencere süresi UYAP’ın belge adını başlıkta göstermesine kadardır. Tüm sayfaların hazır olma süresini ölçmez.

| Örnek | Sayfa | DPI | Süre | CPU | RSS MiB | Geçici KiB | UDF bayt | Pencere | Benzerlik en düşük / ortanca |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| v1 · tarama | 1 | 150 | 0,25 | 0,03 | 27,3 | 4 | 20.319 | 5,16 | 0,975 / 0,975 |
| v10 · PDF | 10 | 150 | 0,90 | 0,39 | 41,1 | 4 | 1.966.770 | 12,28 | 0,946 / 0,978 |
| f30 · PDF | 30 | 98 | 1,07 | 0,63 | 51,4 | 4 | 3.222.724 | 9,23 | 0,951 / 0,978 |
| f50 · PDF | 50 | 76 | 1,36 | 0,78 | 56,5 | 4 | 3.760.487 | 20,50 | 0,945 / 0,977 |
| f100 · PDF | 100 | 72 | 6,23 | 3,68 | 53,8 | 4 | 2.049.745 | 7,14 | 0,923 / 0,970 |
| f16 · PDF | 16 | 134 | 2,07 | 0,91 | 73,9 | 4 | 5.479.775 | 26,94 | 0,943 / 0,982 |
| fw16 · DOCX görsel | 16 | 134 | 6,07 | 0,91 | 75,2 | 1.376 | 5.464.860 | 9,66 | 0,761 / 0,955 |
| fm17 · karma PDF | 17 | 130 | 1,60 | 0,78 | 73,0 | 4 | 5.335.983 | 15,58 | 0,941 / 0,975 |
| d16 · DOCX düzenlenebilir | 16 | — | 0,36 | 0,06 | 23,5 | 4 | 172.028 | 6,25 | 0,148 / 0,375 |
| d100 · DOCX düzenlenebilir | 100 | — | 0,95 | 0,26 | 51,0 | 4 | 121.841 | 10,22 | 0,128 / 0,376 |
| review16 · kayıplı inceleme | 27 | — | 0,18 | 0,03 | 15,1 | 4 | 12.557 | 14,61 | Sayfa sayısı değişti |

**Ölçüm yöntemi.** Resmî 5.4.20 Linux arayüzü, Xvfb, her çalıştırmada yeni kullanıcı dizini ve `-Xmx200m`. 8 görsel dönüşümde 240 sayfa, ayrıca 2 düzenlenebilir DOCX’te 116 sayfa için bağımsız referans ile ekran görüntüsü eşleştirildi. Referans `pdftoppm` ile 96 DPI’da oluşturuldu. Gri tonlara dönüştürülen görseller 2 piksel yumuşatılıp üçte bir ölçeğe indirildi. Sayfa, editör görüntüsü içinde kaydırılarak en yüksek normalize mürekkep benzerliği bulundu. Skorlar renk eşitliğini, okunabilirliği, metin doğruluğunu veya her kenarın görünürlüğünü ölçmez. Aynı sayfa numarasında farklı içerik olduğunda düzenlenebilir modun skoru özellikle düşer.

İlk f16 açılışında editör stderr akışında bir kez `Premature end of file` bildirdi. ZIP ve yapı testleri geçti. Aynı UDF temiz profille tekrar açıldı, 16 ekran kaydı alındı ve stderr boş kaldı. İlk iletinin nedeni doğrulanamadı. Deneme aracı bu hata biçimini de yakalıyor. Karma PDF’nin kaydırma sırasında alınan bir görüntüsü nedeniyle çekim daha uzun beklemeyle tekrarlandı. Bazı çok sayfalı denemelerde editörün PDF dışa aktarımı boş dosya bıraktı. Karşılaştırma bu yüzden doğrudan ekrandan yapıldı.

### Bellek sınırı

Önceki 50 sayfalık 91 DPI ve 100 sayfalık 72 DPI RGB sürümlerinde resmî editörün 200 MiB Java belleği tükendi. 100 sayfalık eski çıktı normal yazmada reddedildi ve yalnız laboratuvar denemesi için ayrıca alındı. Yeni çizim, sayfa alanından hesaplanan 80 MiB RGB hedefini kullanıyor. 72 DPI’da hâlâ büyükse sayfa başına indeksli PNG deneniyor. 96 MiB üzerindeki tahmini görüntü belleği aktarım hatası üretiyor. Bu tahmin JVM toplamını kapsamaz.

100 sayfalık son örnekte 90 sayfanın yakın renkleri birleştirildi. RGB kanal başına üst fark 255’te 2. Kalan 10 sayfa RGB olarak kaldı. Tahmini görüntü belleği 60.047.400 bayta indi ve tek UDF açıldı. Çözünürlük ve renk değişiklikleri kullanıcıya bildiriliyor. Açıkça seçilen CLI DPI değeri korunuyor. Fotoğraf ağırlıklı başka belgeler yine sınırı aşabilir. Belgeler otomatik olarak bölünmüyor.

Sabit çözünürlükle yeniden denemede 50 sayfada `--dpi 91` yaklaşık 114,5 MiB, 100 sayfada `--dpi 72` yaklaşık 143,2 MiB görüntü belleği gerektirdi. İki komut da `validate.uyap_jvm_heap_exceeded` ile 3 döndürdü ve dosya yazmadı. 96 MiB eşiği Udfora’nın koruyucu sınırıdır. Otomatik seçim 72 DPI’da dahi uygun sayfalarda renk paleti kullanabilir.

## Tasarım kararları ve güvenlik

- **Tek motor.** Dokuz Rust paketi korunuyor. `udfora-convert` ve alt katmanları arayüz bağımlılığı taşımıyor. Otomatik seçim gerçek düzenlenebilir dönüşümü bellekte değerlendiriyor. Geç sayfalardaki taramalar da hesaba katılıyor. Elle seçilen mod izin alınmadan değiştirilmiyor.
- **Yazma denetimi.** Yapısal hata veya güvenlik hatası, `--allow-degraded` açıkken de yazmayı engelliyor. Tanılama listesi dolduğunda kritik hata işaretleri korunuyor. Bir kaşe veya barkod olabilecek küçük üst kenar görselleri artık antet varsayımıyla atlanmıyor. Yazma atomik. İnceleme kopyası otomatik açılmıyor.
- **Yerel ofis işlemi.** Bu Linux denemesinde LibreOffice 24.2.7.2 ve bubblewrap işletim sistemi yalıtımı kullanıldı. Geçici profil, makro ve bağlantı engeli, 90 saniye varsayılan süre sınırı ve alt süreç temizliği var. Kayıtlı hesap sonuçları, profilin korunması ve iptal sınandı. Bir test süreci dışarıdan durdurulduğunda geçici kopyanın sistemin varsayılan izinleriyle kalabildiği görüldü. Bu sentetik kopya doğrulanıp kaldırıldı. Artık Unix üzerinde çalışma dizini ilk oluşturulduğu anda 0700, Udfora’nın yazdığı çalışma dosyaları 0600 izinleriyle sınırlandırılıyor. Zorla sonlandırmadan kalmış klasörlerin temizliği yalnızca Udfora işaretli, kullanıcıya ait, bir saatten eski dizinleri kapsıyor. [Diğer sistemlerdeki koruma düzeyi](LOCAL-RENDERING.md) farklı olabilir. Vekil sunucu ayarları tek başına işletim sistemi düzeyinde ağ yalıtımı sağlamaz.
- **Gizlilik.** Dönüşüm için internet, telemetri, hesap veya sürekli çalışan hizmet gerekmiyor. `formats` çıktısı ofis uygulamasının kurulum yolunu göstermiyor. CLI’nin standart çıktısı ve JSON sonuçları dosya yolları içerebilir. XML içeriği için açık istek gerekir. Bu verileri genel günlüklerde paylaşmayın. Kaynak imza kopyalanmıyor.

## UYAP sınırları ve arayüz

- Resmî editör durum çubuğunda A4, A5, B5, Letter ve Legal adları görüldü. A3 örneği uyarıyla A4’e uyarlandı. Baskı ölçüsü ayrıca doğrulanmadı. `urlLinkData` içeren HTTPS örneği mavi ve altı çizili açıldı. Dış adres ziyaret edilmedi.
- Dikey birleşimler, aradaki çizgileri kaldırılan ayrı hücrelere dönüştürülüyor. Hücre boşlukları paragraf girintileriyle taklit ediliyor. Ortak kenarı komşu hücre de çizebilir. Çift çizgi, gölgelendirme ve tek belgedeki karma sayfa düzeni birebir korunamıyor. Yazı tipi değişimi satır ve sayfa kaymasına neden olabiliyor.
- BMP dışındaki bilinen semboller okunabilir karşılıkla ve uyarıyla yazılıyor. Örneğin pano emojisi `[pano]` oluyor. Bilinmeyen karakter için kod açıkça gösteriliyor ve varsayılan yazma duruyor. Ayrıntılar [UDF başvurusunda](UDF-SPECIFICATION.md).
- Iced arayüzü Türkçe dosya adı, klavye ile dönüşüm, 900 × 600 pencere, yan yana görüntü, dil değişimi ve yazılımsal çizimle sınandı. 10 sayfalık PDF ve 2 sayfalık DOCX örneklerinde masaüstü ve CLI aynı baytları üretti. DOCX için yerel LibreOffice önizlemesi açıldı ve işlem sonunda geçici çalışma dizini kalmadı. Önizleme hangi motorun kullanıldığını gösteriyor. Kırmızı işaretler iki yerel önizlemenin farklılaştığı yerler. Resmî editörün görsel onayı uygulama içinde **kullanılamıyor**.

| Arayüz denetimi | Düzeltilen davranış |
| --- | --- |
| `crates/udfora-desktop/src/views/detail.rs:80` | Çıktı adı ve boyutu tam genişlikte alt satırda. 900 × 600 pencerede uzun Türkçe adlarla iki dilde de dosya uzantısı ve boyutu okunuyor. |
| `crates/udfora-desktop/src/views/detail.rs:323` | Küçük pencerede uyarı kesilmiyor. İlk uyarı kısa metinle veya satır kaydırmayla gösteriliyor. |
| `crates/udfora-desktop/src/views/detail.rs:570` | LibreOffice düğmesi ve açıklaması dar panelde ayrı satırlara alındı. TXT ve PDF önizlemesiz Pages dosyalarına çalışmayacak düğme sunulmuyor. |
| `crates/udfora-desktop/src/views/findings.rs:153` | Dikey birleşim ayrımı diğer tablo ve satır farklarını gizlemiyor. Bağlantı sayıları karşılaştırılıyor. |
| `crates/udfora-desktop/src/views/settings.rs:83` | Otomatik çözünürlük ve renk azaltımının bulgularda bildirileceği açıklanıyor. |

## Çalıştırma ve dağıtım durumu

`UDFORA_REQUIRE_LIBREOFFICE=1 cargo test --workspace --locked --no-fail-fast -j2` komutu 0 ile tamamlandı. Test koşucusunun `ignored` saydığı iki yardımcı işlem, profil ve iptal testleri tarafından ayrı süreçlerde başlatılıyor. Bu iki üst test de geçti. Çalışma alanının optimize derlemesi, `cargo fmt --all -- --check`, tüm hedeflerde `clippy -D warnings` ve kabuk betikleri için ShellCheck başarılı. Unix dosya izinleri ayrıca `umask 000` altında sınandı. Canlı ofis işleminde dizin 0700, kaynak kopyası ve profil ayar dosyası 0600, son UDF 0600 olarak ölçüldü.

| Platform | Kanıt |
| --- | --- |
| Linux x64 | Optimize çalışma alanı, birim ve entegrasyon testleri, Xvfb altında gerçek Iced ve UYAP pencereleri. Geçici kullanıcı dizininde menü iki kez kuruldu. Nautilus betiği Türkçe adlı TXT ve HEIF örneklerini dönüştürdü. İki kez kaldırıldı ve menü dosyası kalmadı. |
| Linux ARM64 | Motor, CLI, platform ve test hedeflerinde çapraz `cargo check`. |
| Windows x64 GNU ve ARM64 MSVC | Aynı çapraz denetim. Kayıt defteri dosyaları Linux’ta oluşturuldu. Gerçek Explorer oturumu yok. |
| macOS Intel ve Apple Silicon | Aynı çapraz denetim. Finder iş akışları Linux’ta oluşturuldu. MacBook’a bağlanılmadı. |

Çapraz denetimlerde masaüstü paketi kapsam dışındaydı. Diğer işletim sistemlerinde bağlantılama, uygulama açılışı, dosya ilişkisi ve font ölçüleri doğrulanmadı. GitHub Actions yapılandırması beş çalıştırıcı hedefi ve Windows ARM64 çapraz denetimi içeriyor. Dört sabitlenmiş eylem başvurusu erişilebilir durumdaydı ve iş akışı `actionlint 1.7.12` ile denetlendi. Bu çalışma ağacında uzak Git deposu tanımlanmadığı için sunucu tarafı CI sonucu yok. Ana derlemede Rust 1.100.1 kullanıldı. Asgari Rust 1.92.0 ile masaüstü dışındaki çalışma alanı ayrıca `cargo check --locked` denetiminden geçti.

Apache-2.0 korunuyor. `cargo deny` lisans, duyuru, kaynak ve yasak kontrollerini geçti. Yinelenen bağımlılık sürümleri ve kullanılmayan iki lisans izni için uyarılar var. [Bağımlılıklar](DEPENDENCIES.md) ve [Unicode bildirimi](../LICENSES/Unicode-3.0.txt) güncellendi. UYAP veya LibreOffice ikilileri dağıtıma eklenmedi.

Geliştirme derlemesinde `zune-heic` 0.5.3 açık. [Çözücü projesinin lisans açıklamasına](https://docs.rs/zune-heic/latest/zune_heic/#patents) göre açık kaynak kod lisansı, dağıtım için HEVC patent haklarını tek başına güvence altına almıyor. Bu dağıtım değerlendirmesi yapılmadı. `--no-default-features` ile çözücü ve ilgili menü girdileri çıkarılabiliyor. Bu yapılandırmada tüm hedefler ve Clippy denetlendi. CLI ile platformun 41 testi, masaüstünün 69 testi ve HEIF için iki motor testi geçti. Bu koşular genel test sayısına eklenmedi.

## Kanıtların yeri ve sonraki adım

Yerel dizin `.local-fixtures/phase03/README.md`. İçinde yan yana görüntüler, sayfa ölçümleri, dönüştürme ve doğrulama JSON dosyaları, 17 biçimin ayrı süreleri, eski bellek hataları ve SHA-256 listesi var. Bu dizin Git dışında tutuluyor. Yeniden çalıştırma için [uyumluluk kılavuzu](../tests/compatibility/README.md), [ölçüm betiği](../scripts/bench.sh) ve [regresyon kaydı](../tests/regression/README.md) kullanılabilir.

Sonraki öncelikler gerçek Windows ve macOS oturumlarında arayüz ve menü denemeleri, baskı ve e-imza iş akışlarının yetkili test ortamında doğrulanması ve kurulum paketleri. Belge bazlı incelemede küçük yazı, kaşe, tablonun devam satırları, kenarlar, hücre içi boşluklar ve baskı alanına sığma özellikle kontrol edilmeli.
