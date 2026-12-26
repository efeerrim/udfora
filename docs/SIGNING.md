# UDF and electronic signatures · UDF ve elektronik imza

## Türkçe

[İlk deneme için yedi kısa adımı izleyin](IMZA-DENEMESI.md). Çevrimdışı paketteki `source/plain.docx` ile başlayın. Aşağıdaki ayrıntılı kontrolleri her işletim sistemi için ayrı kaydedin.

Udfora imzasız yeni bir belge üretir. Kaynak imza, doğrulama kodu ve imzalayan kimliği aktarılmaz. İmzayı yalnız yetkili kullanıcı kendi ortamında resmî UYAP Doküman Editörü ile atabilir. Bir UDF'nin açılması, kaydedilmesi veya imza penceresinin görünmesi, imzanın oluştuğunu ya da geçerli olduğunu göstermez.

**Deneme öncesi**. Yalnız bu paketteki sentetik dosyalarla, orijinallerin dışında açılmış boş bir deneme klasöründe çalışın. Her UDF’nin bir kopyasını alın. Sağlanan SHA256SUMS yalnız başlangıç dosyalarını denetler. Bir belgeyi göndermeyin, bir dava veya hasta dosyasına bağlamayın. Donanım, imza yetkisi ve ayrıca açık onay yoksa aşağıdaki 3. adımda durun.

1. İşletim sisteminize uygun [resmî editör](https://www.uyap.gov.tr/UYAP-Editor) ile imzasız kopyayı açın. Sürüm ve sayfa sayısını yazın. Tüm sayfaları ve görünür değerleri kaynakla karşılaştırın. Küçük yazı, çizgi, imge, dipnot ve taşmaları kontrol edin. Görsel kopyalarda metin aranamayabilir.
2. **Dosya → Farklı Kaydet** ile yeni bir UDF oluşturun. Editörü kapatıp bu kopyayı yeniden açın. Sayfa sayısı, metin, görsel sırası ve tablo değerleri aynı kalmalı. Udfora'nın `validate` komutu yalnız yapısal bir ek kontroldür.
3. **Araçlar → İmzala** komutunu açın. Salt hazırlık denemesinde kart takmadan ilerleyin ve ilk donanım uyarısında veya sertifika seçiminde iptal edin. Sertifika bilgisi, kart numarası veya PIN ekranı kaydetmeyin. Mobil imza başlatmayın.
4. **Yalnız ayrıca yetkilendirilmiş fiziksel deneme**. [Resmî kılavuzu](https://www.uyap.gov.tr/Uyap-Editor-Yardim) ve kurum prosedürünü izleyin. Test sertifikası ve yetkili kişi uygun olmadığı sürece imza oluşturmayın. Özel anahtar, PIN veya kimlik değeri Udfora'ya, günlüğe veya deneme formuna girilmez. Akıllı kart ara katmanı ve güncel sertifika doğrulaması gerekebilir. Ağ gerektiren sertifika veya zaman damgası işlemlerini bu çevrimdışı testin dışında değerlendirin. Koruma ayarlarını devre dışı bırakmayın.
5. İmzalı kopyayı düzenlemeden, kapatıp resmî editörde yeniden açın. İmza durumunu kurumun onayladığı doğrulama aracıyla denetleyin. İçeriği her sayfada imza öncesi kopyayla tekrar karşılaştırın. İmza verisi ekleneceği için tüm ZIP baytlarının aynı olması beklenmez. Sayfalar, görseller, tutarlar, sıralama veya imza doğrulaması başarısız olursa kabul etmeyin. İmzalı kopyayı yeniden kaydetmeyin. Yalnız anonim sonuçları not edin.

| Platform | Hazırlık ve dikkat |
| --- | --- |
| Windows 10/11 | UYAP Editörü'nü açıp Dosya menüsünü kullanın. Yetkili fiziksel deneme için işletim sistemi mimarisi ve kart sağlayıcısının uyumlu sürümünü doğrulayın. Öntanımlı uygulama değişikliği gerekmez. |
| macOS | Intel veya Apple Silicon'a uygun editörü Finder'dan açın. Gerekli klasöre erişim iznini doğrulayın. Gatekeeper'ı kapatmayın. Kart ara katmanının editör mimarisiyle uyumunu sağlayıcıdan teyit edin. |
| Linux | Editörde **Dosya → Aç** ile UDF'yi seçin. Arşiv yöneticisi görünürse Birlikte Aç seçeneğini kullanın. Kart denemesi yalnız yetkili ortamda ve sağlayıcının desteklediği ara katmanla yapılır. |

## English

Install the native build on an approved device. Copy `source/plain.docx` to an empty test folder, convert with Auto and open the new UDF in the official editor. It should contain the one-page editable text “İş sözleşmesi”. Use a separate copy for Save As and close it before reopening. Authorizing an actual signature is a separate decision. Follow the [official instructions](https://www.uyap.gov.tr/Uyap-Editor-Yardim) and the verification steps below.

Udfora produces an unsigned document. It never transfers a signature or verification code. The offline checks end at the first device or certificate prompt. A successful handoff proves neither a valid signature nor acceptance by a portal.

1. Work with copies of the synthetic files. Open the copy from the [official editor](https://www.uyap.gov.tr/UYAP-Editor). Compare each page, amount, border and picture. Record the platform, architecture, application versions and anonymous case ID.
2. Save As a new UDF, close the editor and reopen that copy. Repeat the comparison. A structural check by Udfora is a separate result.
3. Start Tools → Sign without a card. Cancel at the first prompt. Do not select mobile signing or record any identity, key or PIN.
4. Only an authorized operator with explicit approval and suitable test credentials may run the physical test using the [official instructions](https://www.uyap.gov.tr/Uyap-Editor-Yardim). Use platform-compatible middleware for Windows, macOS or Linux. Keep normal OS and editor protections enabled. Online trust, revocation or timestamp checks may require a separate authorized environment.
5. Reopen the signed test copy without editing or resaving it. Verify the signature in an approved tool and compare every page with the unsigned copy. Record pass, fail or blocked for each step. A signature changes archive bytes. Never attach signed files, certificates, personal identifiers or screenshots of credential prompts to the report.

## Local fixture checks

| ID | Input | Expected unsigned output |
| --- | --- | --- |
| plain | DOCX | One editable page, two Turkish words (“İş sözleşmesi”). |
| stamp | PDF | One image page, two lines including “Decision” next to a red cross. |
| brief | DOCX | Two image pages, merged cells, amount 12.500,00 TL, blue circle. Inspect the entire second page. |

A test document can contain synthetic legal terminology. It must remain outside case files. Do not use any of these samples as a real contract or filing.
