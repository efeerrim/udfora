# Udfora ile ilk dönüşüm

[English](USAGE-EN.md) · [Belge türleri ve sınırlar](../README.tr.md#biçimler-ve-sınırlar) · [Deneme sonuçları](PHASE-05.md)

İlk denemede gizli bilgi içermeyen kısa bir belge kullanın. Örneğin yerel bir metin dosyasına “İşlem 100,00 TL” ve “Ölçüm 0,025” satırlarını yazın. Bir bulut klasörüne kaydetmeyin.

## Kurulum

[Linux veya Windows paketini](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.1) seçin. Dosyanın özetini [SHA256SUMS](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/SHA256SUMS) ile karşılaştırın. Paketlerde yayıncı imzası yok. Linux ARM64 ve her iki Windows sürümü deneysel. Kurulum engellenirse güvenlik ayarlarını değiştirmeyin.

- [Linux](LINUX.md) için işlemcinize ve dağıtımınıza uygun DEB veya RPM paketini açın. Udfora'da **Ayarlar → Sağ tıklama menüsü** bölümünden komutları ekleyin. Kullanıcı arşiviyle kurulumda komutlar kurulum sırasında eklenir.
- [Windows](../packaging/windows/README.md) için kullanıcı kurucusunu çalıştırın veya taşınabilir ZIP'i ayrı bir klasöre çıkarıp `udfora-desktop.exe` dosyasını açın. Windows 11'de **Daha fazla seçenek göster** menüsüne bakın. Gerçek Windows oturumu henüz sınanmadı.
- [macOS](../packaging/macos/README.md) desteği kaynak kodunda korunuyor. Bu beta için DMG dağıtılmıyor.

Dönüşüm için Java, Python, hesap veya internet bağlantısı gerekmez. **Ayarlar** yerel bileşenlerin durumunu gösterir. DOC ve XLS dosyaları ile Office belgelerinin Görsel Koruma işlemi için ayrıca LibreOffice Writer ve Calc gerekir. Bileşenler eksikse güvenilir bir kurulumdan sonra **Yeniden ara** seçeneğini kullanın. Udfora bunları otomatik indirmez. Bu deneme paketlerinde HEIC/HEIF çözücüsü yoktur.

## Sağ tıklayarak dönüştürme

1. Udfora kapalıyken bir veya daha fazla yerel belge seçin. Dolphin'de **Udfora**, Nautilus ve Caja'da **Betikler**, Thunar'da **Gönder** bölümüne bakın. Nemo komutları doğrudan gösterir.
2. **UDF'ye dönüştür** seçeneği Otomatik modda çalışır. Çıktı kaynakla aynı klasöre yazılır. Mevcut bir dosya aynı adı taşıyorsa korunur. Başka adla kaydetmek için masaüstü uygulamasını kullanın.
3. **UDF'ye dönüştür ve aç** aynı işlemi uygular ve doğrulanmış sonucu sistemin UDF uygulamasına gönderir. Dosya kaydedilip açılmazsa klasördeki UDF'ye sağ tıklayın. **Birlikte Aç** ile UYAP Doküman Editörü'nü veya uygun bir uygulamayı seçin.
4. Her dosyanın sonucunu kontrol edin. Büyük seçimler için masaüstü kuyruğunu kullanın. Bir toplu işlemde en fazla beş belge açılır. Windows'un klasik menüsü her dosya için ayrı işlem başlatabilir.

## Ne zaman hangi biçimi kullanmalı?

| Seçim | Sonuç |
| --- | --- |
| **Otomatik** | Düzenlenebilir içeriği korumaya çalışır. Risk gördüğünde sayfa görüntülerini seçebilir veya işlemi durdurabilir. Kararı ve nedenlerini dosyanın bulgularında okuyun. |
| **Düzenlenebilir** | Metin ve desteklenen tablo yapıları düzenlenebilir. Sayfa akışı, satır sonları ve fontlar değişebilir. Tamamı taranmış bir PDF açıkça reddedilir. |
| **Görsel Koruma** | Sayfalar görüntü olur. Metin üzerinde arama ve düzenleme kaybolur. Büyük belgelerde çözünürlük otomatik azalabilir. Küçük rakamları ve sayfa kenarlarını ayrıca inceleyin. |

Elle seçilen biçim korunur. Yalnız başka bir biçimle devam etmek istiyorsanız ilgili yeniden deneme düğmesini kullanın. Pages için yalnız gömülü PDF önizlemesi değerlendirilebilir. Önizleme eksik veya eski olabileceği için bu yolu Otomatik seçmez.

**Baskıda bir karakter eksik görünebilir** uyarısında işlem durur. Belgeyi kaynak uygulamasında PDF olarak kaydedin. PDF’yi büyütüp simgeleri, tutarları ve birimleri tek tek inceleyin. Bir karakter kopyalanabiliyor olsa bile ekranda boş kare görünebilir. Yalnızca kontrol ettiğiniz PDF’yi dönüştürün.

## Masaüstü ve son kontrol

**Belge seç** ile dosya ekleyin veya desteklenen ortamlarda pencereye sürükleyin. Wayland'da **Ctrl+O** ile dosya seçin. GNOME denemesinde seçim penceresi erişilebilirlik ağacında göründü ancak Udfora'nın kendi denetimleri görünmedi. Dönüştürmeyi başlatın. Tek satırı veya tüm sırayı durdurabilirsiniz. Kaydedilmiş dosyalar yerinde kalır. **Ayarlar** altında dili, sistem/açık/koyu temayı, başlangıç biçimini, kayıt yerini, ad çakışmalarını, görüntü kalitesini ve aynı anda çalışacak belge sayısını yönetebilirsiniz. Büyük dosyalarda tek çalışan seçin. Sağ tık komutlarının kayıt konumu ve biçimi sabittir.

Kaynak ve UDF'yi yan yana inceleyin. **Bulgular** bölümünde seçilen yolu ve uyarıları kontrol edin. Yerel sayfa düzeni yaklaşık olabilir. **UDF'yi aç** ile resmî editörde sayfa sırasını, metinleri, tutarları, ondalıkları, dipnotları, imza alanlarını, tabloları ve görselleri aslıyla karşılaştırın. Kaynakta kırpılmış içerik görüntü kopyasında da eksik kalabilir. Fark varsa işlem yapmadan önce kaynağı ayrı bir kopyada gözden geçirin.

| İşlem | Kısayol |
| --- | --- |
| Seç, dönüştür, durdur | Ctrl+O, Ctrl+Enter, Ctrl+. |
| Ayarlar, geri | Ctrl+, ve Esc |
| Odak, etkinleştirme | Tab, Shift+Tab, Enter veya Boşluk |
| Sayfa ve yakınlaştırma | Page Up/Down, Ctrl + artı/eksi, Ctrl+0 |
| UDF'yi veya klasörünü aç | Ctrl+Shift+O, Ctrl+Shift+F |

macOS'ta Ctrl yerine Command kullanın. Udfora imzasız UDF üretir. İmza işlemini [resmî editörde ayrıca uygulayın](SIGNING.md). Udfora PIN istemez. Belge içeriği gönderilmez. Seçtiğiniz hedef klasör ayarlara yazılabilir. İşletim sistemi, dosya seçici ve görüntüleyici kendi geçmişlerini tutabilir. Gizli işlemler için [yerel yalıtım sınırlarını](LOCAL-RENDERING.md) değerlendirin.
