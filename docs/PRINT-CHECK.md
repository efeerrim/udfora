# Fiziksel baskı kontrolü · Printed page check

## Türkçe

Bu yordam, **Udfora-Print-checks-0.1.0-beta.1.zip** paketindeki sentetik laboratuvar raporuyla yapılır. Klinik veya hukuki karar vermek için kullanmayın. Örnekleri bir ağ hizmetine göndermeyin. Gerçek imza gerekmez.

1. Paketi yerel bir klasöre çıkarın. `source/P100.pdf` ve `source/D100.docx` kaynaklarını saklayın. Her birinin kopyasını ayrı, boş bir klasöre alın. Udfora ile **Otomatik** dönüştürün. Doğrulama reddederse durun. `reference/P100.udf` önceki denemeye ait bir karşılaştırma dosyasıdır. Yeni sonucu ayrı kaydedin.
2. PDF'yi yerel PDF okuyucuda, yeni UDF'yi resmî UYAP Doküman Editörü'nde açın. DOCX'in baskı önizlemesini de kendi uygulamasında kontrol edin. Her biri için uygulama sürümünü ve gerçek sayfa sayısını yazın. 100 sayfa ve sayfa başına 12 ölçüm beklenir. Etiketleri sayfa olarak saymayın.
3. **Ön deneme** için önce yalnız 1, 22, 24, 50 ve 100. sayfaları yazdırın. Aynı yazıcı, A4 kâğıt, aynı kalite, gerçek boyut (%100) ve tek yüz kullanın. Sığdırma, taslak ve toner tasarrufunu kapatmak mümkün değilse ayarı kaydedin. Yazıcı kenarlarda uyarı verirse önce sebebini inceleyin. Sürücü, çözünürlük, renk seçimi ve ölçeği `setup.tsv` dosyasına yazın.
4. **Cevap anahtarını açmadan** PDF ile UDF baskılarını ayrı okuyun. `readings.tsv` dosyasına her değeri nokta ve son sıfırlar dahil aynen yazın. Satır 1 ilk ölçümdür. Birimi, üst ve alt sınırı, kenar sütunlarını, tablo çizgilerini ve grafik yazılarını kontrol edin. Seçilemiyorsa tahmin etmeyin, “okunamadı” yazın.
5. Bağımsız bir ikinci okuyucu şüpheli satırları tekrar okusun. Özellikle 22. sayfanın 6. ve 24. sayfanın 3. satırlarını kontrol edin. Sonra `answers/values.tsv` ile karşılaştırın. Kaynak baskısında da kayıp varsa bunu ayrı işaretleyin. OCR sonucunu kendi sütununa yazın. Bir ondalık işaret bile belirsizse o ayarda kullanım onayı vermeyin.
6. Ön deneme 60 ölçümü kapsar. Tüm belgeyi doğrulamak için diğer sayfaları da aynı koşullarda okuyun. Sayfa atlama, kopya, sıra değişikliği, eksik çizgi veya değer farkı olmamalı. Yalnız incelenen sayfa ve değer sayısını raporlayın. DOCX ve PDF'den üretilen UDF'leri ancak tüm dosya özetleri aynıysa tek sonuç olarak değerlendirin.

İki çıktı arasındaki ayrımı koruyun. Aynı sayı kaynakta ve UDF'de doğruysa OCR'nin farklı okuması ayrı bir bulgudur. Ekran görüntüsü, yazıcı önizlemesi veya 300 DPI benzetimi fiziksel kâğıt sonucunu göstermez.

## English

Use only the synthetic **Udfora-Print-checks** kit. Copy each original to a separate empty local folder. Convert in **Auto** and stop on rejection. Keep the included reference UDF separate. Record the viewer, Udfora and official editor versions. Check page order and the actual count of 100 pages with 12 measurements each.

Print pages 1, 22, 24, 50 and 100 from the original PDF and newly generated UDF on the same printer. Check the original DOCX print preview as well. Use A4, actual size, single-sided and normal quality. Record the driver, scaling, resolution and colour in `setup.tsv`. Note any printer margin warning. Keep all output private.

Read the two printouts independently, before opening the answer key. Enter measurements exactly, including decimal points, trailing zeros and units, in `readings.tsv`. Mark anything uncertain as unreadable. Check borders, headings, edges, charts and footer. Ask a second reader to check uncertain readings, particularly page 22 row 6 and page 24 row 3. Compare with `answers/values.tsv`. Keep source, output and optional OCR results separate.

A five-page trial covers 60 readings. A complete check covers all 1,200 values and all 100 pages, including order and repetitions. Record only the subset actually checked. A missing or ambiguous decimal, missing line or reordered page blocks acceptance for the tested settings. Share results between outputs only when their full file hashes agree.
