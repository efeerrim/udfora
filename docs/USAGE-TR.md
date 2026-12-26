# Udfora’yı kurun ve ilk belgenizi dönüştürün

**Türkçe** | [English](USAGE-EN.md) · [Ana sayfa](../README.md) · [Dosya türleri](../README.md#hangi-dosyaları-dönüştürebilirim)

[Windows](#windows-10-ve-11) · [Pardus](#pardus-25) · [Ubuntu, Debian ve Mint](#ubuntu-debian-ve-linux-mint) · [Fedora](#fedora) · [Diğer Linux](#diğer-linux-dağıtımları) · [Sağ tık menüsü](#sağ-tık-menüsü)

Önce işlemci türünüze bakın. Windows’ta **Ayarlar → Sistem → Hakkında → Sistem türü** bölümüne, Linux’ta **Sistem Bilgileri**’ne bakabilirsiniz.

- **x64** çoğu Intel ve AMD bilgisayar içindir. Paket adında `amd64` veya `x86_64` yazar.
- **ARM64** seçeneğini yalnız sisteminizde ARM64 veya `aarch64` yazıyorsa kullanın. 32 bit sistemler için paket yoktur.

> [!IMPORTANT]
> v0.1.0-beta.2 paketleri **imzasızdır**. Bilgisayarınız veya kurumunuz kurulumu engellerse durun. Güvenlik ayarlarını değiştirmeyin. [SHA-256 özeti](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/SHA256SUMS) dosyadaki değişikliği saptamaya yarar, yayımlayan kişinin kimliğini doğrulamaz. Windows sürümleri ve Linux ARM64 için [test kapsamına](#deneme-kapsamı) bakın.

## Windows 10 ve 11

<a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/Udfora-0.1.0-beta.2-x86_64-setup-unsigned.exe"><img src="brand/win-tr.svg" width="336" alt="Windows için İndir · x64 · EXE"></a><br>
<small><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/Udfora-0.1.0-beta.2-aarch64-setup-unsigned.exe">ARM64 için indir · EXE</a></small>

<kbd>İndirilenler</kbd> → <kbd>setup-unsigned.exe</kbd> → <kbd>Başlat</kbd> → <kbd>Udfora</kbd>

1. İndirdiğiniz, adı `setup-unsigned.exe` ile biten dosyaya çift tıklayın. Kurulum yalnızca kendi hesabınıza yapılır.
2. **Dosya Gezgini sağ tıklama komutları** seçili kalsın. Kurumunuz buna izin vermiyorsa seçimi kaldırın ve Udfora penceresini kullanın.
3. Örnek dosyaya sağ tıklayın. Windows 11’de önce **Daha fazla seçenek göster**’i açın. **UDF'ye dönüştür** komutunu seçin.

Kurulum yapmadan denemek için [taşınabilir x64 ZIP](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/Udfora-0.1.0-beta.2-x86_64-portable-unsigned.zip) veya [ARM64 ZIP](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/Udfora-0.1.0-beta.2-aarch64-portable-unsigned.zip) indirin. **Tümünü ayıkla** ile boş bir klasöre çıkarıp `udfora-desktop.exe` dosyasını açın. Taşımadan önce eklediğiniz sağ tık komutlarını kaldırın. [Güncelleme ve kaldırma](../packaging/windows/README.md#türkçe)

## Pardus 25

<a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-amd64.deb"><img src="brand/pardus-tr.svg" width="336" alt="Pardus için İndir · x64 · DEB"></a><br>
<small><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-arm64.deb">ARM64 için indir · DEB</a></small>

<kbd>İndirilenler</kbd> → <kbd>.deb</kbd> → <kbd>Pardus Paket Kurucu</kbd> → <kbd>Yükle</kbd>

1. İndirdiğiniz DEB dosyasına çift tıklayın. Arşiv yöneticisi açılırsa dosyaya sağ tıklayıp **Birlikte Aç → Pardus Paket Kurucu** yolunu izleyin.
2. Paket adı **udfora** ve sürüm **0.1.0~beta.2** ise **Yükle**’ye tıklayın. Yalnız sistemin izin verdiği kuruluma devam edin.

   ![Pardus Paket Kurucu’da udfora paketi ve soldaki Yükle düğmesi](images/pardus-install-tr.png)

3. Uygulamalar menüsünden Udfora’yı açın. [Sağ tık menüsünü ekleyin](#sağ-tık-menüsü). Pencereyi kapatın ve örnek belgeye sağ tıklayın.

| Masaüstü | İzlenecek yol |
| --- | --- |
| Xfce · Thunar | **Gönder → UDF'ye dönüştür** |
| GNOME · Dosyalar | **Betikler → UDF'ye dönüştür** |

<details>
<summary>İki masaüstünde de komutun yerini göster</summary>

**Xfce**

![Thunar’da Gönder alt menüsündeki iki Udfora komutu](images/context-tr.png)

**GNOME**

![GNOME Dosyalar’da Betikler menüsünden UDF’ye dönüştür seçimi](images/nautilus-tr.png)

</details>

**Pardus 23 kullanıyorsanız** bu paketi kurmayın. Gereken sistem kitaplığı o sürümde daha eskidir. Elle değiştirmeyin. [Pardus sürümleri](https://pardus.org.tr/surumler/) · [Pardus Paket Kurucu](https://apps.pardus.org.tr/app/pardus-package-installer)

## Ubuntu, Debian ve Linux Mint

<a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-amd64.deb"><img src="brand/deb-tr.svg" width="336" alt="Ubuntu / Debian / Linux Mint · x64 · DEB"></a><br>
<small><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-arm64.deb">ARM64 için indir · DEB</a></small>

<kbd>İndirilenler</kbd> → <kbd>.deb</kbd> → <kbd>Yazılım yöneticisi</kbd> → <kbd>Kur</kbd>

İndirdiğiniz DEB dosyasına çift tıklayın. Gerekirse **Birlikte Aç** ile paket kurucusunu seçin. Gerekli bileşenleri sisteminiz kursun. Ardından [sağ tık menüsünü ekleyin](#sağ-tık-menüsü). Linux paketleri **glibc 2.39** veya üzerini gerektirir. [Debian 13](https://packages.debian.org/trixie/libc6) ve [Ubuntu 24.04](https://packages.ubuntu.com/noble/libc6) bu alt sınırı karşılar. Daha eski bir sistemde bağımlılık hatasını zorla aşmayın.

## Fedora

<a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-x86_64.rpm"><img src="brand/rpm-tr.svg" width="336" alt="Fedora için İndir · x64 · RPM"></a><br>
<small><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-aarch64.rpm">ARM64 için indir · RPM</a></small>

<kbd>İndirilenler</kbd> → <kbd>.rpm</kbd> → <kbd>Discover veya Yazılımlar</kbd> → <kbd>Kur</kbd>

RPM dosyasını çift tıklayarak sistemin yazılım yöneticisinde açın. İmzasız paket reddedilirse durun. Kurulumdan sonra [komutları etkinleştirin](#sağ-tık-menüsü). KDE Dolphin’de sağ tıklayın ve **Udfora** alt menüsüne bakın. GNOME’da **Betikler**’i açın.

## Diğer Linux dağıtımları

<a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-amd64.tar.gz"><img src="brand/linux-tr.svg" width="336" alt="Diğer Linux Dağıtımları · x64 · tar.gz"></a><br>
<small><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-arm64.tar.gz">ARM64 için indir · tar.gz</a></small>

<kbd>.tar.gz</kbd> → <kbd>Buraya çıkar</kbd> → <kbd>install.sh</kbd> → <kbd>Program olarak çalıştır</kbd>

Arşivi boş bir klasöre çıkarın. Çıkan klasördeki `install.sh` dosyasını **normal kullanıcı olarak** çalıştırın. Bu kurulum sağ tık komutlarını da ekler. Dosya yöneticiniz betik çalıştırmıyorsa veya bir bileşen eksikse [Linux rehberine](LINUX.md#türkçe) bakın. Farklı kurulum yöntemlerini aynı hesapta birleştirmeyin.

## macOS — Geliştirme aşamasında

Henüz indirilebilir bir macOS sürümü yok. [Mac için teknik çalışmalar](../packaging/macos/README.md)

## Sağ tık menüsü

Udfora’da **Ayarlar → Sağ tıklama menüsü → Ekle**’yi seçin. Dili değiştirirseniz komutları yeniden ekleyin. Gerekirse dosya yöneticisini kapatıp açın. Kaldırmadan önce aynı satırda **Kaldır**’ı seçin.

![Udfora Ayarlar ekranında Sağ tıklama menüsü satırı ve Ekle ile Kaldır düğmeleri](images/menu-tr.png)

## LibreOffice

Eski Word ve Excel belgeleri (DOC, XLS), bazı önizlemeler ve Office belgelerinde Görsel Koruma için bilgisayarınızda LibreOffice Writer ve Calc gerekir. Eksikse kurumunuzun yazılım yöneticisinden veya [LibreOffice’in kendi sitesinden](https://tr.libreoffice.org/download/) kurun. Udfora’da **Ayarlar → LibreOffice → Yeniden ara**’yı seçin. Udfora bunları otomatik indirmez. Dönüşüm için Java veya Python ayarlamanız gerekmez.

## İlk deneme

Bulutla eşitlenmeyen yerel bir klasörde kısa bir metin belgesi hazırlayın. Örneğin “İşlem 100,00 TL” ve “Ölçüm 0,025” satırlarını yazın. Gerçek dosya, hasta bilgisi veya dava numarası kullanmayın.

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

**Belge ekle** ile dosya ekleyin veya desteklenen ortamlarda pencereye sürükleyin. Wayland'da **Ctrl+O** ile dosya seçin. GNOME denemesinde seçim penceresi erişilebilirlik ağacında göründü ancak Udfora'nın kendi denetimleri görünmedi. Dönüştürmeyi başlatın. Tek satırı veya tüm sırayı durdurabilirsiniz. Kaydedilmiş dosyalar yerinde kalır. **Ayarlar** altında dili, sistem/açık/koyu temayı, başlangıç biçimini, kayıt yerini, ad çakışmalarını, görüntü kalitesini ve aynı anda çalışacak belge sayısını yönetebilirsiniz. Büyük dosyalarda tek çalışan seçin. Sağ tık komutlarının kayıt konumu ve biçimi sabittir.

Kaynak ve UDF'yi yan yana inceleyin. **Bulguları göster** düğmesiyle seçilen yolu ve uyarıları kontrol edin. Yerel sayfa düzeni yaklaşık olabilir. **UDF'yi aç** ile resmî editörde sayfa sırasını, metinleri, tutarları, ondalıkları, dipnotları, imza alanlarını, tabloları ve görselleri aslıyla karşılaştırın. Kaynakta kırpılmış içerik görüntü kopyasında da eksik kalabilir. Fark varsa işlem yapmadan önce kaynağı ayrı bir kopyada gözden geçirin.

| İşlem | Kısayol |
| --- | --- |
| Seç, dönüştür, durdur | Ctrl+O, Ctrl+Enter, Ctrl+. |
| Ayarlar, geri | Ctrl+, ve Esc |
| Odak, etkinleştirme | Tab, Shift+Tab, Enter veya Boşluk |
| Sayfa ve yakınlaştırma | Page Up/Down, Ctrl + artı/eksi, Ctrl+0 |
| UDF'yi veya klasörünü aç | Ctrl+Shift+O, Ctrl+Shift+F |

macOS'ta Ctrl yerine Command kullanın. Udfora imzasız UDF üretir. İmza işlemini [resmî editörde ayrıca uygulayın](SIGNING.md). Udfora PIN istemez. Belge içeriği gönderilmez. Seçtiğiniz hedef klasör ayarlara yazılabilir. İşletim sistemi, dosya seçici ve görüntüleyici kendi geçmişlerini tutabilir. Gizli işlemler için [yerel yalıtım sınırlarını](LOCAL-RENDERING.md) değerlendirin.

## Deneme kapsamı

- **Pardus 25.2 x64** için ikinci betanın DEB dosyasını yalıtılmış bir ortamda Paket Kurucu ile açtık. APT bağımlılık denetimi geçti. Paket içindeki masaüstü uygulaması ve komut satırı aynı örnek metinden birebir aynı UDF’yi üretti. Grafik kurulumun yetkilendirme adımını, fiziksel cihazı, Wayland’ı ve ARM64’ü bu denemeye dahil etmedik. [İlk betada yapılan sağ tık denemeleri](LINUX.md#pardus-252)
- **Windows x64, Windows ARM64 ve Linux ARM64** için [otomatik test sonuçlarını](https://github.com/efeerrim/udfora/actions/workflows/ci.yml) inceleyebilirsiniz. Kurulumu ve dosya yöneticisini gerçek cihazlarda ayrıca doğrulamak gerekiyor. [Diğer Linux denemeleri](LINUX.md#targeted-phase-05-checks)
