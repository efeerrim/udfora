# UYAP'ta güvenli imza denemesi

`Udfora-UYAP-checks-0.1.0-beta.1.zip` paketindeki `source/plain.docx` sentetik bir örnektir. Gerçek dosya, hasta kaydı veya dava evrakı kullanmayın. Hiçbir belgeyi göndermeyin. Bu deneme, UYAP'a evrak sunma işlemi içermez.

1. **Kurun.** Udfora'yı kendi sisteminizde kurun. Sistem bir imza veya güvenlik uyarısıyla kurulumu engellerse durun. Kurumunuzun onayladığı [resmî UYAP Doküman Editörü](https://www.uyap.gov.tr/UYAP-Editor) hazır olmalı.
2. **Dönüştürün.** `source/plain.docx` dosyasının bir kopyasını boş bir klasöre alın. Udfora'da açıp **Otomatik** seçiliyken dönüştürün. Aynı işlem sağ tık menüsünden de yapılabilir. Klasörde yeni bir `plain.udf` oluşmalı.
3. **Açın.** Yeni UDF'yi UYAP Doküman Editörü ile açın. Gerekirse **Birlikte Aç** seçeneğini kullanın. Paketteki `unsigned/plain.udf` yalnız karşılaştırma içindir.
4. **Kontrol edin.** Tek sayfada **İş sözleşmesi** yazmalı. Harflerin ve satırın doğru olduğunu kontrol edin. **Farklı Kaydet** ile bir kopya oluşturun, kapatıp tekrar açın. Metin veya sayfa düzeni değiştiyse durun.
5. **Onayı ayırın.** Hazırlık için **Araçlar → İmzala** penceresine kadar ilerleyip iptal edin. Donanım uyarısı alırsanız kaydedin. **Gerçek imza için ayrıca açık onay ve yetki gerekir.** Ancak bu koşullar sağlandığında imzayı siz, yalnızca resmî yazılım üzerinden, ayrı kopyaya atın. [Resmî yardım](https://www.uyap.gov.tr/Uyap-Editor-Yardim) ve kurum prosedürünüzü izleyin.
6. **Yeniden açın.** Gerçekten imzaladıysanız imzalı dosyayı kapatıp yeniden açın. Düzenlemeyin veya tekrar kaydetmeyin.
7. **İki sonucu ayrı kaydedin.** Yetkili doğrulayıcıda imza geçerliliğini ve imzalanan içeriğin değişmediğini doğrulayın. Metni ve sayfayı 4. adımla karşılaştırın. Doğrulayıcı, kart veya bağlantı yoksa ilgili alanı **doğrulanmadı** bırakın. İmza penceresinin açılması imza geçerliliğini kanıtlamaz.
8. **Baskıyı ayrı kontrol edin.** [Baskı denemesi](PRINT-CHECK.md) için imzasız sentetik laboratuvar örneğini kullanın. Özellikle 22 ve 24. sayfalarda ondalık işaretlerini kâğıttan okuyun. Gerçek imza veya kişisel belge gerekmiyor.

Udfora imza atmaz, PIN istemez ve kaynak belgenin imzasını taşımaz. Örnek paket ve dönüşüm çevrimdışı çalışır. Sertifika durumu denetimi veya mobil imza için kurumun izin verdiği bağlantı gerekebilir. İmza işleminde çevrimdışı başarı varsaymayın.

Sonuç formuna yalnız örnek adı, sistem ve uygulama sürümleri ile kontrol sonuçlarını girin. PIN, özel anahtar, kimlik veya sertifika bilgisi, ekran görüntüsü ya da imzalı dosyayı paylaşmayın. İmzalı kopyayı yalnız kurumun onayladığı yerde saklayın. İşletim sistemine göre ayrıntılar [imza kontrol rehberindedir](SIGNING.md).
