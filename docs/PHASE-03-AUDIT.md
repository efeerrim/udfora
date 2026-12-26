# Udfora Faz 03 | Dönüşüm kalitesi denetimi

25 Aralık 2026 · Linux x86_64 · UYAP Doküman Editörü 5.4.20 · Sentetik belgeler

**Karar — Faz 04 beklemede.** İncelenen 100 sayfalık PDF'nin 100 sayfası da doğru sırayla görüntülendi. Görünür içerikte kenar kırpılması saptanmadı. İncelenen karmaşık belgelerde otomatik mod görsel korumayı seçti. Düzenlenebilir DOCX'te sayfa, tablo ve dipnot akışı hâlâ değişiyor. Özellikle 72 DPI küçük yazı, büyük belge çizimindeki fazladan etiketler ve hesap tablosu baskısı için koşulsuz güvenilirlik onayı verilemiyor.

Bu rapor Faz 03'teki kararları kaydeder. Güncel durumu [beta sürüm notlarından](RELEASE-NOTES.md) takip edin. Ekran görüntüleri, karşılaştırmalar ve çalışma günlükleri özel arşivde korunuyor. Aşağıdaki kanıt adları arşivdeki kayıtları tanımlar. [İlk Faz 03 raporu](PHASE-03.md) bir önceki derlemeye aittir.

## Ne denetlendi?

Üç okuyucu birbirinden bağımsız olarak başlangıç kodunu ve kanıtları inceledi. Ardından düzeltmelerin sonuçlarını yeniden okudu. Kullanıcı belgeleri kullanılmadı.

| İnceleme | İlk bulgu | Denetim kaydı |
|---|---|---|
| Kod ve 405 test | 52 test kaynaktan oluşturulan UDF'de en az bir ögeyi, üçü sayıları kontrol ediyordu. 97 test ara modelde kalıyordu. Otomatik testlerde kaynak ile canlı UYAP ekranını eşleştiren kontrol yoktu. | Sınıflandırma · 405 satır |
| Rapor ve 461 ekran | 461 PNG'nin sağlama toplamı doğru. 435 ayrı dosya içeriği, 418 farklı belge görünümü, durum çubuğuna göre toplam 443 sayfa ve 18 son sayfa tekrarı var. Aynı UDF için bazı gruplar da ekran paylaşıyor. | Ekran envanteri · 35 grup |
| DOCX yerleşimi | İlk görsel aktarımda denklem kaybolmuştu. Düzenlenebilir çıktıda fazladan dipnotlar ile yanlış hücre payları vardı. | Kök nedenler ve karşı deneyler · Son DOCX karşılaştırması |

Eski benzerlik puanının güvenilirliğini değerlendirmek için her ekranı on sayfa ilerideki yanlış referansla eşleştirdik. Yanlış çiftlerin 97'si doğru çiftlerdeki en düşük puanı, 81'i 0,95'i geçti. Bu yüzden tek bir puanı, sıfır hata günlüğünü veya başlık çubuğunu kabul ölçütü olarak kullanmadık. Karşı deney

**Kanıt zinciri.** Her denemede kaynak kopyasını dönüşümden önce ve sonra karşılaştırdık. Çıktı varsa UDF'yi açıp tekrar doğruladık. Canlı editörün açtığı `sample.udf` ile son çıktıyı SHA-256 üzerinden eşledik. Aynı baytlar için aynı ekranı kullandık. Karma belgelerde kaynak PDF veya bağımsız Writer baskısını, UDF içindeki metin, hücre ve resimleri, son olarak UYAP'ta görünen kâğıdı karşılaştırdık. Görüntü sırası, başlıklar, altbilgiler, örnek kimlikleri, sayılar, hücreler, çizgiler ve kenar boşlukları ayrı değerlendirildi.

Kaynak PDF'ler yerel Poppler araçlarıyla 96 DPI'da bağımsız çizildi. DOCX, DOC ve elektronik tablolarda karşılaştırma için yerel LibreOffice baskısı ve kaynağın iç yapısı kullanıldı. Bu baskılar Microsoft Word veya Excel'in üreteceği bütün sayfaları temsil etmeyebilir. Dönüştürücünün kendi görsel doğrulama durumu `Unavailable` olarak kalıyor. Buradaki canlı ekran kanıtı yalnızca incelenen dosya ve ortama ait.

## Beş zor belge

Seçimde iç içe tablo, iki sütun, karma yön, denklem, fotoğraf, metinle taramanın bir aradalığı, çok sayfalı tablo ve 100 sayfalık ölçek belirleyici oldu. P16, D16'nın Writer baskısı. P17, P16'ya bir tarama ekliyor. P100, D100'ün baskısı. Bu akrabalık hangi aşamada fark oluştuğunu gösteriyor. Örnekleri birbirinden bağımsız beş tasarım olarak saymadık.

| Kaynak | Otomatik seçim ve UYAP sayfası | Metin | Görsel ve tablo | Açıkça istenen düzenlenebilir sonuç |
|---|---|---|---|---|
| D16 · DOCX | Görsel 16 → 16 | Denklem görünüyor. 75 kod ve tutar, 225 açıklama satırı kaynak sayfasında. | İç içe tablo, grafik ve ekler görünüyor. Yatay içerik küçülüyor. Fotoğrafın altı kaynak baskısında da kesik. | 16 sayfa. 400 hücre ve beş resim var. Sekiz kalem geç. Üç KLM açıklaması ve A-01 iki sayfaya bölündü. Başlık zemini, başlık tekrarı ve dipnot konumu farklı. |
| P16 · PDF | Görsel 16 → 16 | Başlıklar, kalemler ve açıklamalar görünür. | Tablo, mavi başlık ve kaynakta görünen kenarlar resimde. İkinci sayfada kaynakta da yatay ızgara yok. Yatay grafik dikey kâğıda sığdırılmış. | Reddedildi. İnceleme kopyası 27 sayfa. Dört kayıt bölündü ve resimler kayıp. |
| P17 · PDF | Görsel 17 → 17 | İlk 16 sayfa ve tarama mevcut. Taramanın metin katmanı yok. | Son sayfada renkli üst alan, çerçeve ve altı satır yerinde. Boş hücreler kaynakta da boş. | Reddedildi. İnceleme kopyası 28 sayfa. Taranmış sayfa boş kaldı. |
| D100 · DOCX | Görsel 100 → 100 | 1.200 sonuç, sayfa numaraları ve başlıklar sıralı. | On grafik ve tablo görünümü korunuyor. İlk 45 sayfada boşlukta ek etiket var. | 100 sayfa. 5.200 hücre, 100 başlık rolü ve on grafik var. Mavi dolgu kayıp. Ek etiketlerden bazıları altbilgiye değiyor. |
| P100 · PDF | Görsel 100 → 100 | 1.200 sonuç büyütülerek doğrulandı. 72 DPI'da küçük karakterler inceliyor. | On grafik, sütunların hizası ve kenarlar yerinde. Ek etiketler beyaz alanda. | Reddedildi. İnceleme kopyasında 100 sayfa var. 1.200 sonuç yanlış sütun başlığının altında, on grafik kayıp. |

Görsel çıktıda yazı ve tablolar sayfa resminin parçası. Kullanıcı UYAP'ta metin arayamaz veya hücre düzenleyemez. Tablodaki sayfa sayıları editörün gerçek görüntülerinden alındı. P16, P17 ve P100 için normal düzenleme komutu dosya bırakmadı. Sorunu görmek için yalnız laboratuvarda üretilen kopyalar çıkış kodu 3 ve `degraded` durumunda kaldı.

### D16 · Denklem ve ilk tablo

*Arşiv görüntüsü · D16 ilk sayfada kaynak baskı ve UYAP görsel çıktısı*

### P16 · Yatay grafik

*Arşiv görüntüsü · P16 sekizinci sayfada yatay kaynak grafik ve UYAP ölçeği*

### P17 · Taranmış son sayfa

*Arşiv görüntüsü · P17 son sayfada taramanın çerçevesi, renkli alanı ve satırları*

### D100 · Düzenlenebilir çıktıda görünen fark

*Arşiv görüntüsü · D100 altıncı sayfada kaynak ve elle seçilen düzenlenebilir sonuç*

### P100 · Yüzüncü sayfa

*Arşiv görüntüsü · P100 son sayfada kaynak ile UYAP'taki tablo ve grafik*

## Sayfa kaymaları nasıl ayrıştırıldı?

### Udfora'da düzeltilen nedenler

1. **Satır sonu ve hücre içi boşluk.** Eski yazıcı 8 veya 9 pt metinli hücredeki son karaktere 12 pt veriyor, sıfır boşluğu da varsayılan payla değiştiriyordu. Aynı 55 satırlık tabloda yalnız satır sonu, yalnız hücre payı ve her ikisi değiştirilerek UYAP'ta tekrar ölçüldü. Kaynakla eşleşen 55 satır için iki düzeltme de gerekti. Deney ölçüleri · Kaynak ve sonuç

| Tek sayfadaki satırlar | Eski | Yalnız satır sonu | Yalnız pay | İkisi birlikte | Yalnız başlık rolü |
|---|---:|---:|---:|---:|---:|
| 55 satırlık tablo | 36 | 50 | 44 | **55** | 36 |

DOCX'te belirtilmeyen [üst](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.topmargin?view=openxml-3.0.1) ve [alt](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.bottommargin?view=openxml-3.0.1) paylar, uygulanabilen bir stil veya üst tablo tanımı yoksa sıfır. Yatayda [başlangıç](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.startmargin?view=openxml-3.0.1) ve [bitiş](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.endmargin?view=openxml-3.0.1) payı 115 twip, yani 5,75 pt. Çevrimde açık sıfır ile eksik değer ayrı tutuldu. Pay hücrede bir kez uygulanıyor.

2. **Harflerin çizgiye değmesi.** Görünür alt kenarı olan kontrol belgesinde yalnızca `SpaceBelow` değiştirildi. Yedi sayfadaki 364 hücrede, 84 birim yazısındaki “g” kuyruğunun 51'i sıfır payda çizgiyle birleşti. 1 pt'de birleşme kalmadı ancak 17 yazı çizgiye bitişikti. 2 pt'de temas kalmadı, en küçük ara iki piksel oldu. Bu yüzden görünür alt çizgi ile bitişteki metin arasına en az 2 pt pay konuyor. Bu tercih çizgili satırı uzatabiliyor ve uyarı üretiyor. Beş ölçünün ekranları · Son kontrol

3. **Kaynakta görünmeyen ızgara.** Özgün D16, D30, D50 ve D100 arşivlerinde `styles.xml` vardı, fakat ana belge bu parçaya bağlanmıyordu. Önceden dosya adıyla uygulanan stil fazladan çizgi üretiyor ve metni gizleyebiliyordu. Şimdi ilişki denetleniyor ve bağlantısız parça uyarıyla atlanıyor. D16'nın doğrudan belirtilen 1,5 pt mavi kenarı kaldı. Aynı gövde ve stilleri taşıyan, ilişki eklenmiş kontrol kopyaları da denendi. D30, D50 ve D100'de 9.360 hücrenin tümü kendi kaynağı gibi çizgisiz, bağlı kontrollerde tümü çizgili. Özgün D100 satır yüksekliği 21 pt'den yaklaşık 11 pt'ye indi. Writer karşılığı 10,91 pt. Bağlı kopyalarda sonuç 13 pt, kaynak 11,39 pt. Deney ve hücre sayımı · [OOXML stil parçası](https://c-rex.net/samples/ooxml/e1/Part1/OOXML_P1_Fundamentals_Style_topic_ID0EPZCK.html) · [Tablo stili başvurusu](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.tablestyle?view=openxml-3.0.1)

   Stil parçası hiç bulunmayan eski `TableGrid` örneği için uyumluluk istisnası sürüyor. Bu sezgisel davranış başka belgelerde gerçek stil tanımının yerine geçmez.

4. **Denklem kaybı ve tablonun başlangıcı.** Etkin içerik kapalıyken Writer ilk D16 denklem nesnesini atlıyordu. Tek değişkenli yerel deneyde neden doğrulandı. Güvenlik ayarı korunarak çalışma kopyasındaki yalın satır içi matematik metne çevrildi. İç içe kesir gibi desteklenmeyen yapılar bu yoldan sessizce geçemiyor. [LibreOffice Math](https://help.libreoffice.org/latest/en-GB/text/smath/01/05020000.html?DbPAR=SHARED&System=UNIX) varsayılanı 12 pt. 12, 12,5 ve 13 pt denendi. **12,5 pt bu örnekler için deneysel seçimdir.** Özgün ve ilişkili D16'da 12,5 pt kontrol PDF'sindeki 450 satırın sayfa ve dikey konumu Writer referansıyla eşleşti. UYAP ekranında bu 450 satırın kaynak sayfasında olduğu doğrulandı. Formül düzenlenebilir matematik nesnesi olarak kalmıyor. Tek değişkenli deney · 32 sayfalık takip

5. **Dipnotlar ve başlıklar.** Önceden not arşivindeki başvurulmamış metin de gövdeye ekleniyordu. Artık yalnız başvurulan notlar, ilk başvuru sırasıyla aktarılıyor. Eksik veya çelişkili tanımlar güvenilir başarı sayılmıyor. Tablo başlık satırı `headerRow` olarak yazılıyor. Sayfa sınırı denetimi artık kırımların metin ve resimler arasındaki yerini, tablo denetimi başlık rollerini de karşılaştırıyor. D16'nın 16 sayfası

6. **PDF metni ve resimleri.** Kaynakta görünen 100 tutarına görünmez bir sıfır ekleyen üç örnekte önceki otomatik çıktı 1000 yazıyordu. Kırpma, çok düşük opaklık ve çok küçük metin ayrı denendi. Şimdi sayfa ve şekil sınırı, metin çizim modu, renk, opaklık, üstünü örten şekiller, sıralama, vektör işaretler ve büyütülmüş küçük resimler değerlendiriliyor. Görüntüyü değiştirmeyen beş gizli rakam kontrolü, 100 ile aynı görsel çıktıyı verdi. Görünür 100 ve 1000 ayrı ve düzenlenebilir kaldı. Bu kontroller tüm olası PDF katmanları için gizlilik sertifikası sağlamaz. Önce ve sonra · Kaynak deneyleri

   Görünümü güvenilir biçimde çizilemeyen dolu form ve işaretler, XFA, eksik sayfalar ve onarımla okunabilen bazı kaynaklar engelleniyor. Bağlantının kenarı belirtilmediğinde 1 pt olarak değerlendiriliyor. Varsayılan ve açık 1 pt örnekleri bağımsız çizimde aynı 1.742 kırmızı pikseli içerdi. Güvenilir görünüm bulunmadığı için ikisi de engellendi. Açık 0 pt geçti. Bağlantının tıklanabilir hedefi UDF'ye taşınmıyor. Öneri ve sonuç bu kaybı bildiriyor. [Adobe PDF Reference 1.5, Border](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.5_v6.pdf#page=583)

### Kalan farkın kaynağı

| Gözlem | Kanıta göre neden | Güvenli kullanım |
|---|---|---|
| Düzenlenebilir D16'da 001–003, 018–019, 034–035 ve 051 birer sayfa geç. 017, 050, 067 açıklamaları iki sayfada. A-01 ilk iki sayfaya bölünüyor. Grafik 8'den 9'a, açıklama 11'den 10'a, ekler 13–16'dan 12–15'e, dipnot 1'den 16'ya gidiyor. | Udfora iki sütunu tek akışa indiriyor ve dipnotu gövde sonuna taşıyor. UDF'nin doğrulanmış tek sayfa biçimi, yönü belge çapında tutuyor. Satır sarımı UYAP ve yerel fontlara da bağlı. Bu kaymanın tamamını biçime yüklemek için kanıt yok. | Otomatik mod görseli seçiyor. İki sütun kontrolü iki kaynak sayfasını görselde iki, düzenlenebilirde üç sayfa gösteriyor. |
| D16'da 194 hücrede dolgu var, mavi başlık zemini yok. Devam sayfalarında başlık tekrarlanmıyor. | Dolgu ve başlık bilgisi UDF'de var. 5.4.20'de denenmiş nitelikler ve başlık rolü bu görüntüyü üretmedi. Bu gözlem diğer sürümler için evrensel bir yasak kanıtlamıyor. | Görsel çıktı tabloyu çizilmiş biçimde koruyor. Düzenlenebilir sürümde başlık tekrarına güvenilmiyor. [UDF bulguları](UDF-SPECIFICATION.md) |
| Yatay sayfalar dikey sayfanın içine küçülüyor. D16 sayfa 10 fotoğrafının altı kesik. | Yatay içeriği oranı bozmadan sığdırmak Udfora'nın tercihidir. Fotoğrafın 23,87 pt'lik alt bölümü, yaklaşık 74 piksel sırası, iki kaynak Writer baskısında da kesilmiş. Düzenlenebilir UDF'de özgün JPEG tam. | Büyük görsel uyarısı veriliyor. Kaynak baskısı da kesikse görüntü boyu veya sayfa düzeni kaynakta düzeltilmeli. Ölçüler |
| Eşit sayfa sayısıyla yanlış sütun. | Düzenlenebilir PDF yolunda tablo, hücre ve resimler UYAP'a ulaşmadan kaybolmuş. Sekmeyle ayrılan gövde değerleri, başlıklarına göre sağa 202–203 piksel kaymış. Bu, Udfora'nın metin çıkarma sınırı. | P30, P50 ve P100'de toplam 2.160 sonuç ve 18 grafik için düzenlenebilir kayıt reddedildi. Beş PDF'nin 213 kaynak sayfası ve 235 inceleme sayfası |
| Aynı yazı tipi adıyla farklı sarım. | UDF'de Arial, Times New Roman ve D16'da Courier New isteniyor. Referans PDF'de Liberation Sans, Liberation Serif, Noto Sans ve Liberation Mono kullanılmış. Swing'in her karakter için yüklediği font belirlenmedi. | Karakter ve konum ayrı kontrol edildi. Font eşitliği onaylanmadı. |
| Eski DOC'ta 004, 020, 036, 052, 068 devamları sonraki sayfada. | Aynı kaynağın iki Writer profili arasındaki tek değişken etkin içerik engeliydi. Korunan profille üretilen baskı UDF ile uyumlu. Bu farkın UYAP çiziminden önce oluştuğu görüldü. | Etkin içerik engeli duruyor. Basılı sayfada konum kritikse kaynak uygulamadan denetlenmiş PDF kullanılmalı. DOC karşı deneyi |

## Yüz sayfalık dosyanın tamamı

**P100'de sayfa sırası 1–100, dört kenar tam.** D100 ve P100'ün otomatik ve görsel çıktılarının dördü de bayt bayt aynı (SHA-256 başlangıcı `0ea30a044821`). Dördü aynı UYAP oturumunu paylaşıyor. Her sayfada bölüm ve altbilgi numarası, satır dizisi ve on iki değer kontrol edildi. UYAP ekranında kâğıt 833 × 1.176 veya 1.177 piksel. İlk 100 tam sayfanın görüntü özetleri farklı. 101. ekran son sayfanın tekrarı. Kaynakta görünen koyu içerik, solda en az 83, üstte 48, sağda 68, altta 57 piksel boşlukla ekrana sığıyor. On grafik doğru sayfalarda. Her sayfanın ölçümü · Kenarlar · Kaynak, gömülü resim ve ekran özetleri

**Okunabilirlik sınırı.** 1.200 sonucun tamamı iki aşamalı şablon eşleştirmesinde ve %265 büyütülmüş ekranın görsel modelle okunmasında kaynakla eşleşti. Bağımsız bir insan okuma deneyi yapılmadı. Tesseract gri tonda 1.015, kontrast artırıldığında 1.061 değer okudu. İki koşudan en az birinde 1.080 sonuç doğruydu. Bazı “İ” noktaları inceldi. 72 DPI ve sınırlı renk paletiyle küçük yazının baskıda güvenle okunabildiği kanıtlanmadı. 1.200 değer · Ayrı okuma

**Editörün çizdiği ek yazılar.** P100 görsel kopyasında gerçek 99 sayfa kesmesine ek olarak 1–45. sayfalarda “Sayfa Sonu” yazısı göründü. Bu 45 alanın tamamı gömülü resimlerde beyaz. D100 düzenlenebilir kopyasında 86 sayfada 90 ek yazı görüldü. Kırkı altbilginin 2–7 açık gri kenar pikseliyle çakıştı. Dördü birim başlığının yanına, 46'sı boşluğa geldi. Sonuç rakamlarını örten yazı bulunmadı.

Yalnız deneme sürecinde Java XRender kapatılarak aynı UDF'ler yeniden açıldı. Her iki dosyada gerçek 99 kesme kaldı, ek yazıların sayısı sıfır oldu. Bu fark Linux, Java ve Xvfb çizim yoluyla ilişkili. UDF'de bu ek “Sayfa Sonu” yazıları veya bunlara karşılık gelen fazladan sayfa kaydı yok. Kullanıcının UYAP veya Java ayarları değiştirilmedi. Baskı ve başka işletim sistemleri için sonuç çıkarmıyoruz. P100 varsayılan · P100 karşı deneyi · D100 piksel farkları

## 17 biçim, 17 ayrı kaynak kontrolü

Bu tablo ilk Faz 03 ofis setinin aynı dosyalarını kullanıyor. Her satırda en az bir çıktı resmî editörde açıldı. 16 dosyada otomatik seçim kabul edildi. Pages örneğinde yalnızca elle seçilen görsel çıktı incelendi. Örnek sayısı, ilgili biçimdeki tüm belgelerin uyumunu göstermek için yetersiz.

| Kaynak | Seçim | UYAP sayfa | Doğrulanan içerik ve kalan fark |
|---|---|---:|---|
| DOCX | Görsel | 2 | Türkçe metin, tablo, simge, daire ve ikinci sayfa grafiği yerinde. Düzenlenebilirde birleşim ve kenar gösterimi farklı. |
| DOC | Görsel | 16 | Denklem ve 75 kod sıralı. Beş devam satırı kayıyor. Düzenlenebilir komut desteklenmeyen resimde durdu. |
| ODT | Görsel | 3 | Ön ve son yazı ile A1–B6 tam. İki tablo parçasında dörder yatay, üçer dikey çizgi kesintisiz. Alt boşluk en az 4, üst 5 piksel. Düzenlenebilirde 2 sayfa. |
| RTF | Düzenlenebilir | 1 | “Test 123” ve “Second” tam. Font ve boşluk farkı mümkün. |
| TXT | Düzenlenebilir | 1 | “Türkçe belge” ile “İstanbul — Iğdır” doğru. Kaynak sabit sayfa tanımlamıyor. |
| HTML | Düzenlenebilir | 1 | “İzmir” ve tablodaki “12” yerinde. Tarayıcıların bütün stil davranışları sınanmadı. |
| PDF | Görsel | 10 | Sayfa ve altbilgi 1–10. 120 ölçümden 116'sı OCR'de, dört ondalık nokta ayrıca piksel kontrolünde. Başlıktaki “30 SAYFA” kaynak alıntıda da var. |
| XLSX | Düzenlenebilir | 3 | İki çalışma sayfası, 250 fiziksel hücre, 64 kayıtlı sonuç. C3 ve boş D3 ayrı. Calc baskısı A1'i kesiyor. |
| XLS | Düzenlenebilir | 3 | BIFF8 kaydındaki 250 konum ve 64 sonuç eşleşti. Yazdırma başlığı ve sayfa numarası konumu değişebiliyor. |
| ODS | Düzenlenebilir | 3 | 250 konum ve 64 sonuç tam. İlk iki sayfa 37. satırda ayrılıyor, XLSX ve XLS'te sınır 34. satır. |
| PNG | Görsel | 1 | 1.240 × 1.754 RGB değerleri tam. Küçültülen grafiğin basılı olarak okunması sınanmadı. |
| JPEG | Görsel | 1 | EXIF yönünden sonra 300 × 400 RGB eşleşti. |
| TIFF | Görsel | 3 | Üç çerçeve doğru sırayla göründü, her birinde gömülü RGB tam. |
| BMP | Görsel | 1 | 32 × 32 turuncu alan eşleşti. Örnek çok basit, ayrıntılı desen veya yön garantisi vermez. |
| WebP | Görsel | 1 | Beyazla birleştirilmiş RGB eşleşti. Saydamlık katmanı kalmıyor. Hareketli örnek engellendi. |
| HEIC | Görsel | 1 | Önceki bağımsız libheif çözümüne ait RGB ile aynı. Bu turda bağımsız çözücü tekrar çalıştırılmadı. Tek durağan fotoğraf sınandı. |
| Pages | Otomatik ret, elle görsel | 1 | Paket yalnız `QuickLook/Preview.pdf` içeriyor. Görüntü bu PDF ile uyumlu. Özgün Pages nesnelerinin varlığı, önizlemenin güncelliği veya bütün sayfaları içerdiği doğrulanamıyor. |

14 ofis ve resim biçiminin bağımsız kontrolü · Üç hesap tablosunun 750 konumu · Çizgi ve boşluk ölçüleri

### Hesap tablosunda yanlış başarı nasıl önlendi?

- XLSX ve XLS'te metin taşmasına yer açmak için boş bir komşunun gerçek bir birleşim gibi yazıldığı bulundu. İki örnekte de 249 görünen fiziksel hücre 250'ye döndü. Üç tablonun her birinde 189 dolu, 61 boş konum ve 64 kaydedilmiş sonuç doğrulandı. Dokuz UYAP sayfasının kâğıt görüntüsü değişmedi. Bu durum yalnız ekranın yapısal hatayı kaçırabileceğini gösteriyor. ODS'de uzun başlığın boş komşulara yayılması ayrı bir uyarı ve sınır olarak sürüyor.
- Calc baskısında ilk hücrenin metni kesiliyordu. Bu üç örnekte otomatik mod düzenlenebilir hücreleri seçti. Elle görsel baskılar normal koşuda reddedildi. Kayıplı inceleme kopyaları yalnız farkı göstermek için tutuldu.
- Dar sütunda 2534478 ile 2899999 aynı `###` veya `3E+06` görüntüsüne, 2534.91 ile 2534.76 ise aynı 2535'e dönüşebiliyordu. Basit sayıların işareti, basamakları, ayırıcı konumu, metin ve tekrar sayıları yerel baskı PDF'siyle karşılaştırılıyor. Kayıtlı sonuç yoksa desteklenen XLSX formülü için korumalı yerel hesaplamadaki aynı hücre de denetleniyor.
- Yedi dar örnekte öneri ve otomatik işlem dosya bırakmadan durdu. Dört geniş örnekte 2534478, 2899999, 2534.91 ve yerel hesaplanan 2534478 değerleri gömülü resim ve UYAP ekranından okundu. Bu yöntem formül matematiğini bağımsız olarak kanıtlamıyor. Değerlerin kendi sütununda olmasını genel olarak garanti etmiyor. Yerelleştirilmiş sayı biçimlerinde tedbirli ret mümkün. On bir çalışma kitabı · Düzeltme öncesi eşit çıktılar

## Otomatik mod, elle seçim ve bildirimler

76 ayrı sentetik kaynaktaki **196 denemenin 117'sinde doğrulama geçti, 71'inde dosya yazılmadı, sekizinde yalnız inceleme kopyası üretildi**. Bu dağılım kasıtlı biçimde sorunlu örnekler içerir. Gerçek kullanıcılarda beklenen başarı yüzdesi olarak yorumlanamaz. Toplam 125 dosyada 71 ayrı UDF içeriği var. 125 çıktı da resmî editörde açılmış bir örnekle bayt bayt aynı. Son eşleme · Bağımsız doğrulama

| Otomatik işlem | Dosya | Kararın dayanağı |
|---|---:|---|
| Düzenlenebilir | 13 | Yalın metin veya belgenin kaydedilmiş hücre değerlerini bu yolla korumak mümkün. |
| Görsel Koruma | 43 | Taranmış sayfa, çizim, sütun, yerleşim kaybı veya yalnız görüntü içeren kaynak. Düzenlenebilirlik kaybı bildirildi. |
| Dosyasız ret | 20 | Gerekli bölüm eksik, kaynak veya baskı doğrulanamıyor ya da desteklenmeyen yapı var. |

- İki sütun veya bölünecek tablo gibi tek bir önemli bulgu görsel seçimi tetikleyebiliyor. Gerekli çizici yoksa güvensiz bir otomatik kopya yazılmıyor. Doğrulanamayan Pages önizlemesi de otomatik modda duruyor. Desteklenmeyen hareketli PNG ve WebP başlangıç karesiyle temsil edilmiyor.
- Elle seçilen düzenlenebilir mod hiçbir denemede sessizce değişmedi. Metin katmanı olmayan tarama ve kayıplı karmaşık PDF'ler bu seçimde reddedildi. Kullanıcı düzenlenebilir DOCX seçtiğinde bilinen yerleşim farklarını inceleyebiliyor. Bu seçimin sonuçları kaynakla birebir aynı olmayabilir.
- Otomatik seçim `--allow-degraded` verilse bile eksik kopya yazmıyor. Elle istenen inceleme kopyası yalnız kaynak karşılaştırması yapıldıysa ve yalnız içerik kaybı varsa yazılabilir. Yapı, güvenlik veya eksik doğrulama hiçbir seçenekle atlanamaz. UDF'nin tek başına `validate` denetiminden geçmesi, kaynak sadakatini kanıtlamaz. Sekiz inceleme kopyasının kayıpları dönüşüm raporunda bulunuyor.
- Sağ tık yolunda görsel belge sayısı ile arama ve düzenleme kaybı bildiriliyor. Açıcı başarısız olursa kaydedilen dosya korunuyor. Eylem tek dosyada 1, toplu arızada 10 döndürüyor. Otomatik reddedilen belge açılmıyor. Linux'ta taklit açıcı ve bildirim servisiyle Türkçe ve İngilizce on senaryo çalıştırıldı. Başarılı yazma, başarısız açma · Ret · Toplu sonuç

### Arayüz kontrolü

Geliştirme sırasında Antislop ve teslim kontrolünde web-design-guidelines'ın uygulanabilir okunabilirlik, durum, hata, taşma ve klavye ölçütleri kullanıldı. Yerel Iced ekranında 1.300 × 860 boyutta dosya seçimi, klavyeyle dönüştürme, iki sayfa, dil ve ayarlar kontrol edildi. İki sayfalık DOCX'te CLI ve masaüstü aynı UDF'yi üretti. Hatalı iki çalışma kitabında kaynak korundu ve çıktı oluşmadı. Sayfa 1 · Sayfa 2 · Türkçe ret · İngilizce ret

| Konum | Giderilen sorun |
|---|---|
| `crates/udfora-desktop/src/views/settings.rs:149` | Sürüm satırına yedi kez basılınca açılan gizli metin kaldırıldı. Sürüm ve lisans görünür kaldı. |
| `crates/udfora-desktop/src/views/findings.rs:79` ve `crates/udfora-cli/src/formats.rs:153` | İki seçenek de kullanılamıyorsa arayüz bir mod önermiyor. Bu durumda CLI'nin JSON önerisi `null` ve çıkış kodu sıfırdan farklı. |
| `crates/udfora-convert/src/recommend.rs:387` ve `:451` | Seçilmeyen düzenlenebilir denemenin bulgularının hangi aşamaya ait olduğu açıkça gösteriliyor. |
| `crates/udfora-desktop/src/views/sidebar.rs:103` ve `crates/udfora-desktop/src/text.rs:482` | Sol listedeki uzun baskı uyarısının kesilmesi ve teknik ayrıntıdaki geçersiz komut önerisi giderildi. |
| `crates/udfora-cli/src/convert.rs:471` ve `:652` | Açma başarısızlığı ve görsel mod kaybı ayrı bildiriliyor. |

Sağ tarafın devamı kaydırmalı. Her masaüstü bildirim sunucusunda metnin tamamının gösterilmesi, gerçek dosya yöneticileri ve erişilebilirlik araçlarıyla tam kullanım doğrulanmadı. Uygulamanın yerel önizlemesi üzerinde UYAP çizimi olmadığı belirtiliyor.

## Performans

32 durum üç kez ölçüldü. Süreler ortanca, bellek ve disk değerleri üç koşudaki en yüksek ölçüm. **RAM** sütunu dönüştürücünün ve alt süreçlerinin yaklaşık 10 ms aralıkla gözlenen toplam yerleşik belleğidir. Paylaşılan sayfalar birden fazla kez sayılabilir ve kısa zirveler kaçabilir. CPU, kullanıcı ve sistem işlemci sürelerinin toplamı. Haricî çizici süreçleri için bu toplam eksik kalabilir. Geçici alan çıktı hariç ayrılan disk bloklarını, UDF sütunu nihai dosya boyunu gösteriyor. Sıfır, örnekleme aralığında ayrılan geçici blok görülmediği anlamına geliyor.

| Kaynak ve seçim | Süre sn | CPU sn | RAM MiB | Geçici MiB | UDF MiB | UYAP ilk sayfa sn | UYAP tepe MiB | UYAP CPU sn |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| D16 otomatik görsel | 1,871 | 0,571 | 291,79 | 1,344 | 5,180 | 6,235 | 383,11 | 16,04 |
| D16 düzenlenebilir | 0,076 | 0,039 | 23,36 | 0 | 0,164 | 4,281 | 327,57 | 13,48 |
| P16 otomatik görsel | 0,596 | 0,575 | 76,68 | 0 | 5,226 | 6,174 | 380,84 | 20,79 |
| P17 otomatik görsel | 0,596 | 0,575 | 74,73 | 0 | 5,089 | 5,971 | 380,73 | 18,87 |
| D30 otomatik görsel | 1,905 | 0,460 | 299,82 | 1,535 | 3,073 | 5,125 | 358,18 | 15,90 |
| P30 otomatik görsel | 0,490 | 0,474 | 53,12 | 0 | 3,073 | 5,125 | 358,18 | 15,90 |
| D50 otomatik görsel | 2,291 | 0,599 | 312,38 | 2,547 | 3,586 | 5,594 | 357,43 | 19,16 |
| P50 otomatik görsel | 0,585 | 0,562 | 59,88 | 0 | 3,586 | 5,594 | 357,43 | 19,16 |
| D100 otomatik görsel | 4,780 | 2,440 | 344,97 | 4,664 | 1,955 | 4,216 | 347,14 | 24,70 |
| D100 düzenlenebilir | 0,171 | 0,157 | 49,59 | 0 | 0,110 | 5,186 | 375,94 | 34,32 |
| P100 otomatik görsel | 2,440 | 2,427 | 59,56 | 0 | 1,955 | 4,216 | 347,14 | 24,70 |

P100'de açıkça seçilen düzenlenebilir işlem ortanca 0,388 saniyede reddedildi, dosya yazmadı. Görsel kopya için UYAP ilk sayfa süreleri 4,216, 3,654 ve 4,626 saniyeydi. Başlık çubuğu ayrı kaydedildi. İlk sayfa süresi, başlangıçtan itibaren referans mürekkebinin %99,3'ünden fazlasını gösteren, anlamlı farkı 600 pikselin altında iki ardışık ekranın ilkine kadar ölçüldü. Tekrarlar arasında en az 125 ms var. UYAP tepe bellek ve CPU değeri ayrıca yapılan tüm sayfaların kaydırma oturumuna ait. Paylaşılan Linux makinesinde disk önbelleği sıfırlanmadı.

32 durumun aralıkları, CPU, RSS ve disk ölçümleri · UYAP başlık, sayfa ve giriş/çıkış ölçümleri · İlk P100 açılışının kareleri

## Testler ve güvenlik

**462 başarılı, sıfır başarısız.** İlk 405 test paket, test hedefi ve işlev adıyla eşleştirildi. 57 yeni test ayrıca listelendi. Günlükteki iki `ignored` yardımcı, geçen üst testlerin kendi başlattığı ayrı süreçlerde çalışıyor. Bu iki yardımcı toplamda ikinci kez sayılmadı. LibreOffice'in kurulu olması zorunlu tutularak koşuldu. Ham test günlüğü · 405 eşleme · 57 yeni test

Üç eski DOCX örneğinde eksik bir dipnot başvurusu ve iki stil ilişkisi tamamlandı. Önceki doğrulama ifadeleri korundu. İlişkisiz stilin ve başvurulmamış notun atlanması ayrıca sınandı. [Yüz sayfa testi](../tests/regression/media.rs) artık her sayfaya birbirinden farklı numara, yedi bitlik görüntü işareti ve dört köşe işareti koyuyor. Sıra değişimi, resim tekrarı, kenar kesilmesi ve yanlış sayfa sınırı tespit edilebiliyor. Bu sentetik testin belgesi canlı editörde okunan P100 raporundan ayrı.

| Alan | Yapılan kontrol ve sonuç |
|---|---|
| Yapı ve sadakat | Kaynak karşılaştırması olmayan sonuç, `--allow-degraded` ile bile yazılamıyor. Kırımların yerleri ve başlık rolleri denetleniyor. Mevcut sıralı resim kontrolüne ters sıra ve tekrar karşı örnekleri eklendi. |
| Hatalı veya kötü amaçlı girdi | ZIP şişmesi, yol geçişi, yinelenen girdiler, XML sınırları, bozuk veya şifreli ofis arşivleri, etkin içerik, dış bağlantı, sınırsız görüntü ve metin çoğalması, makro, kesilen süreç ve kaynak dosyanın korunması sınandı. [Regresyon kayıtları](../tests/regression/README.md) |
| Ağ ve dosya kalıntısı | İlk XLS ölçümünde LibreOffice, yazıcı keşfi için yerel IP üzerinden 631 numaralı porta iki bağlantı denemişti. Unix'te yazıcı hedefi artık yalıtılmış geçici dizindeki bir soket yolu. Yeni CLI ve çocuk süreçlerinin 47 ayrı `strace` koşusunda IPv4/IPv6 girişimi, geçici dosya veya deneme ev dizininde kalıntı görülmedi. Yerel Unix soketleri ve yalıtım için Netlink kullanımı var. Önceki deney · 47 iz · Ana grup · Para örnekleri · Diğer kontroller |
| Özgün belgeler | 196 denemede kaynaklar bayt düzeyinde aynı kaldı. Ayrılmış geçici klasörlerin tamamı boş olarak kaldırılabildi. Başlangıçtaki Faz 03 arşivinin 980 dosyasının sağlama toplamı yeniden doğrulandı. |
| Gizli davranış ve bağımlılıklar | Gizli sürüm tıklaması, yapay hücre birleşimi kodu ve yinelenen `zip` test bağımlılığı kaldırıldı. Dokuz paketin kaynakları ve dönüşüm yolu incelendi. Telemetri veya kullanım analitiği saptanmadı. Yeni üretim bağımlılığı eklenmedi. Bu sonuç belirli kaynak sürümü ve çalıştırılan örneklerle sınırlı. |
| Kalite ve lisans | Biçimlendirme, Clippy, testler, Linux yerel derleme, HEIC kapalı derleme kontrolü, ShellCheck ve actionlint geçti. `cargo deny` güvenlik duyurusu, yasak, lisans ve kaynak kontrollerini geçti. 41 çoklu sürüm ve kullanılmayan iki izin listesi girdisi uyarısı var. Bunlar gizlenmedi. Bağımlılık kaydı |
| Platformlar | Linux x86_64 CLI ve Iced çalıştırıldı. Apple x86_64 ve ARM64, Windows GNU x86_64 ve MSVC ARM64, Linux ARM64 hedeflerinde masaüstü hariç çalışma alanı `cargo check` denetiminden geçti. Bu beş çapraz kontrolde çalıştırma veya son bağlama yapılmadı. Gerçek Windows ve macOS kurulumu, fontlar, açıcılar ve UYAP sınanmadı. |

Varsayılan özellikler kapalıyken tüm çalışma alanının derleme kontrolü, 282 motor testi ve 46 CLI ve platform testi geçti. HEIC çözücüsü olmadan geçerli bir HEIC fotoğrafı açıkça reddedildi. Ek olarak 48 mod denemesi ve 40 ek karşı kontrol çalıştırıldı. Tekrarlar 462 Rust testi veya ana 196 deneme toplamına eklenmedi.

## Açık riskler ve karar

- **Düzenlenebilir sayfa sadakati açık.** Özellikle net bir sayfa konumuna bağlı beyanlar, dipnotlar, dikey birleşimler ve çok sayfalı tablolar kaynakla karşılaştırılmalı. Başlık tekrarı, dolgu, fiziksel baskı boyu ve gerçek font eşitliği kanıtlanmadı.
- **Görsel sayfaların sınırı var.** Kaynak baskısında zaten kesilmiş bölgeyi geri getirmiyor. Küçük metin, karma kâğıt yönleri, formüller ve seçilen baskı alanı kritik. Büyük belgelerdeki ek ekran etiketleri başka Java, ekran ve baskı ortamlarında tekrarlanmalı.
- **Kapsam sentetik belgelerle sınırlı.** Bu deneyler elektronik imza, gerçek adli başvuru, UYAP sunucusunun kabulü, tıbbi kullanıma uygunluk veya bütün dosya çeşitleri hakkında onay sağlamaz. Bir formülün aynı uygulamada yeniden hesaplanıp basılması, doğru matematiksel sonucu bağımsız olarak kanıtlamaz.
- **Dağıtım yapılmadı.** Apache-2.0 değişmedi. Özel çalışma kopyasından dışarı aktarım, MacBook erişimi, commit, birleştirme veya sürüm yayımlama yapılmadı. Faz 04 başlatılmadı.

Yeni bir aşama kararı öncesi en önemli doğrulamalar, karma düzenlenebilir belgelerin her sayfadaki hücre ve dipnot ilişkileri, bağımsız baskı ortamlarındaki okunabilirlik ve gerçek Windows/macOS UYAP sonuçlarıdır.
