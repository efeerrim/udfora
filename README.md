<p align="center">
  <strong>Türkçe</strong> &nbsp; | &nbsp; <a href="README.en.md" lang="en">English</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/banner-dark.svg">
    <img src="docs/brand/banner-light.svg" alt="Udfora" width="100%">
  </picture>
</p>

<h1 align="center">Belgeleriniz sizin bilgisayarınızda kalır. Her zaman.</h1>

<p align="center">
  Udfora, Word, PDF, Excel ve diğer belgelerinizi sağ tıkla UYAP’ın kullandığı <strong>UDF biçimine</strong> dönüştürür.<br>
  Ücretsiz, açık kaynak ve tamamen çevrimdışı. Hesap açmanız gerekmez.
</p>

<p align="center">
  <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-x86_64-setup-unsigned.exe"><img src="docs/brand/win-tr.svg" width="336" alt="Windows için İndir · x64 · EXE"></a><br>
  <sub><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-aarch64-setup-unsigned.exe">ARM64&nbsp;kurucu</a> · <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-x86_64-portable-unsigned.zip">Taşınabilir&nbsp;x64</a> · <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-aarch64-portable-unsigned.zip">Taşınabilir&nbsp;ARM64</a></sub>
</p>

<p align="center">
  <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.deb"><img src="docs/brand/pardus-tr.svg" width="336" alt="Pardus için İndir · x64 · DEB"></a>
  <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.deb"><img src="docs/brand/deb-tr.svg" width="336" alt="Ubuntu / Debian / Linux Mint için İndir · x64 · DEB"></a><br>
  <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-x86_64.rpm"><img src="docs/brand/rpm-tr.svg" width="336" alt="Fedora için İndir · x64 · RPM"></a>
  <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.tar.gz"><img src="docs/brand/linux-tr.svg" width="336" alt="Diğer Linux Dağıtımları için İndir · x64 · tar.gz"></a><br>
  <sub>Linux ARM64 &nbsp; <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-arm64.deb">DEB&nbsp;(Pardus&nbsp;dâhil)</a> · <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-aarch64.rpm">Fedora&nbsp;RPM</a> · <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-arm64.tar.gz">Diğer&nbsp;Linux</a></sub>
</p>

<p align="center">
  <strong>macOS — Geliştirme aşamasında</strong><br>
  Henüz indirilebilir bir macOS sürümü yok.
</p>

<p align="center">
  <strong><a href="docs/USAGE-TR.md">Resimli kurulum rehberi</a></strong> · <a href="https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.1">v0.1.0-beta.1</a> · <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/SHA256SUMS">Dosya özetleri (SHA-256)</a>
</p>

**Hangi dosyayı seçmeliyim?** Çoğu Intel ve AMD bilgisayarda büyük **x64** düğmesini kullanın. Sistem bilgilerinizde **ARM64** veya **aarch64** yazıyorsa alttaki ARM64 bağlantısını seçin. [Pardus 25 kurulumu](docs/USAGE-TR.md#pardus-25) için ayrı bir paket gerekmez.

**Paketler imzasızdır.** Sisteminiz kurulumu engellerse güvenlik ayarlarını kapatmayın. Windows x64 ve ARM64 [otomatik testleri geçti](https://github.com/efeerrim/udfora/actions/runs/52000262990). Her iki Windows sürümünde ve Linux ARM64’te kurulum ve sağ tık henüz fiziksel cihazda doğrulanmadı.

## Sağ tıkla UDF’ye dönüştürün

Udfora’yı açmadan bir veya birkaç dosyayı dönüştürebilirsiniz. Aşağıdaki örnekte Pardus’ta bir Word belgesinin yanına UDF kopyası kaydediliyor.

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/context-tr.png">
  <img src="docs/images/context-tr.gif" alt="Pardus’ta teslim tutanağına sağ tıklanıp Gönder ve UDF’ye dönüştür seçiliyor. Yeni UDF, DOCX dosyasının yanında beliriyor." width="100%">
</picture>

[Sağ tık işlemini yeniden izle](docs/images/context-tr.gif) · [Menüyü sabit görüntüde incele](docs/images/context-tr.png)

## Üç adımda kullanım

1. **Belgenizi seçin.** İlk denemede kişisel bilgi içermeyen kısa bir belge kullanın. Komut görünmüyorsa [sağ tık menüsünü etkinleştirin](docs/USAGE-TR.md#sağ-tık-menüsü).
2. **Sağ tıklayıp “UDF'ye dönüştür”ü seçin.** Udfora uygun yöntemi otomatik seçer. Sonucu hemen görmek için **UDF'ye dönüştür ve aç** komutunu kullanabilirsiniz.
3. **Kaynakla karşılaştırın.** Yeni UDF aynı klasöre kaydedilir. Asıl belge ve varsa aynı adlı UDF korunur. İmzalamadan veya UYAP’a yüklemeden önce resmî UYAP Doküman Editörü’nde her sayfayı, tutarları, ölçüleri, tabloları ve görselleri kontrol edin.

### Belgeniz ve UDF yan yana

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/preview-dark-tr.png">
  <img src="docs/images/preview-light-tr.png" alt="Udfora’da bir Word belgesinin aslı ve düzenlenebilir UDF önizlemesi yan yana. Otomatik mod seçili." width="100%">
</picture>

Uygulamadaki önizleme yaklaşık sayfa düzenini gösterir. **Bulguları göster** düğmesinden uyarıları okuyun. Son kontrolü resmî editörde yapın.

## Hangi dosyaları dönüştürebilirim?

Udfora, aşağıdaki koşullarla **16 dosya ailesini** UDF’ye dönüştürebilir.

| Belge | Dosya türleri | Bilmeniz gereken |
| --- | --- | --- |
| Word ve metin | DOCX, DOC, ODT, RTF, TXT, HTML | Yazı tipleri ve sayfa sonları değişebilir. |
| PDF | PDF | Taranmış sayfalar görüntü olarak korunabilir. Tarama içindeki yazılar metne çevrilmez. |
| Excel ve hesap tabloları | XLSX, XLS, ODS | Kaydedilmiş değerleri, virgülleri ve yazdırma alanını karşılaştırın. |
| Görseller | PNG, JPEG, TIFF, BMP, WebP | Boyutu ve yönü kontrol edin. HEIC ve HEIF bu pakette kapalıdır. |
| Apple Pages | Pages | Yalnızca dosyadaki PDF önizlemesi, elle seçilen **Görsel Koruma** ile kullanılabilir. Önizleme eski veya eksik olabilir. |

DOC ve XLS dosyalarıyla bazı karmaşık sayfa düzenleri için bilgisayarınızda [LibreOffice](docs/USAGE-TR.md#libreoffice) gerekir. Udfora eksik programları kendiliğinden indirmez.

## Gizlilik ve belge güvenliği

Bir dilekçedeki adres veya rapordaki hasta bilgileri özel kalmalıdır. **Udfora belgelerinizi sunucuya yüklemez.** Dönüşüm kendi bilgisayarınızda gerçekleşir. Bulut hizmeti, internet bağlantısı veya hesap gerekmez. Telemetri ve kullanıcı takibi yoktur.

- Udfora asıl belgeye dokunmadan yeni bir dosya oluşturur. Kaydetmeden önce UDF’nin yapısını ve içeriğini denetler. Gerekli kontroller geçmezse Otomatik mod işlemi durdurur.
- Gizli dosyalar için bulutla eşitlenmeyen yerel bir klasör kullanın. Açtığınız diğer uygulamaların kendi kayıt ve ağ ayarları olabilir. [Gizlilik ayrıntıları](SECURITY.md) · [LibreOffice’in çalışma sınırları](docs/LOCAL-RENDERING.md)

## Sıkça sorulan sorular

**UDF’deki metni değiştirebilir miyim?**

Otomatik mod mümkün olduğunda metni düzenlenebilir tutar. Karmaşık sayfalarda görünümü korumak için görüntü kullanabilir. Bu durumda metin aranamaz veya düzenlenemez. [Yöntemlerin farkları](docs/USAGE-TR.md#ne-zaman-hangi-biçimi-kullanmalı)

**UDF kaydedildi ama açılmadı. Ne yapmalıyım?**

Dosya klasörde duruyorsa sağ tıklayın. **Birlikte Aç** menüsünden UYAP Doküman Editörü’nü seçin. Udfora varsayılan uygulamanızı değiştirmez.

**Resmî bir uygulama mı? Elektronik imza atıyor mu?**

Udfora bağımsız, ücretsiz bir açık kaynak projesidir. Adalet Bakanlığı veya UYAP ürünü değildir. Resmî sertifikası yoktur. Belgeleri imzalamaz ve mevcut imzaları aktarmaz. [Fiziksel e-imza doğrulaması](https://github.com/efeerrim/udfora/issues/4) henüz tamamlanmadı.

**Bir sayfa veya değer farklı görünürse ne yapmalıyım?**

Belgeyi imzalamayın ya da sisteme yüklemeyin. Özellikle karmaşık tablolarda ve tam sayfa fotoğraflarda kaymalar olabilir. [Sorunu bildirin](https://github.com/efeerrim/udfora/issues/new/choose). Gerçek belgeleri, dosya yollarını veya kişisel bilgileri paylaşmayın.

<details>
<summary><strong>Linux’ta terminalden kurulum</strong> · İsteğe bağlı</summary>

Yalnızca dağıtımınıza uygun bloğu **normal kullanıcı olarak** Bash’te çalıştırın. Komutlar işlemcinizi seçer, v0.1.0-beta.1 paketini GitHub’dan indirir ve kurulumdan önce [SHA-256 özetini](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/SHA256SUMS) denetler. İndirme için internet, `curl` ve `sha256sum` gerekir. Paketler imzasızdır. İmza zorunluysa kurulumu durdurun.

Linux paketleri glibc 2.39 veya üzerini gerektirir. APT ve DNF sistem bağımlılıklarını çözer. Kurulumdan sonra **Ayarlar → Sağ tıklama menüsü → Ekle** yolunu izleyin.

### Pardus 25, Debian, Ubuntu ve Linux Mint

```bash
(
  set -eu
  case "$(dpkg --print-architecture)" in
    amd64) cpu=amd64; sha=6f2fd247daded50e77f51d03f0956b4b444d8df35026ea318718a74df6a8794c ;;
    arm64) cpu=arm64; sha=01413b1780c64c408d2eb65ddbe30c5094632db2a56d02cea7a44f35e67d6311 ;;
    *) echo "Bu işlemci için hazır paket yok." >&2; exit 1 ;;
  esac
  work=$(mktemp -d)
  trap 'rm -rf -- "$work"' EXIT
  cd "$work"
  base=https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1
  pkg="udfora-0.1.0-beta.1-linux-$cpu.deb"
  curl -q --proto '=https' --proto-redir '=https' -fL -o "$pkg" "$base/$pkg"
  printf '%s  %s\n' "$sha" "$pkg" | sha256sum --check -
  sudo apt install "./$pkg"
)
```

### Fedora

```bash
(
  set -eu
  case "$(rpm --eval '%{_arch}')" in
    x86_64) cpu=x86_64; sha=2dd6de31143ea3ef6cb31562feac23d96b953e6221fd3882b6207eb04748c14b ;;
    aarch64) cpu=aarch64; sha=93c7a24c7c28d06b743acca19204716a06bd23190184ebe3105438c8a84b5f22 ;;
    *) echo "Bu işlemci için hazır paket yok." >&2; exit 1 ;;
  esac
  work=$(mktemp -d)
  trap 'rm -rf -- "$work"' EXIT
  cd "$work"
  base=https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1
  pkg="udfora-0.1.0-beta.1-linux-$cpu.rpm"
  curl -q --proto '=https' --proto-redir '=https' -fL -o "$pkg" "$base/$pkg"
  printf '%s  %s\n' "$sha" "$pkg" | sha256sum --check -
  sudo dnf install "./$pkg"
)
```

### Diğer Linux dağıtımları

Bu yöntem yalnızca sizin hesabınıza kurar ve sağ tık komutlarını ekler. Önce yazılım yöneticinizden `shared-mime-info`, `xdg-utils`, Fontconfig, X11/Wayland, xkbcommon ve bildirim araçlarının kurulu olduğundan emin olun. Arşiv için GNU tar ve gzip gerekir. [Güncelleme ve kaldırma](docs/LINUX.md#kullanıcı-kurulumu)

```bash
(
  set -eu
  command -v update-mime-database >/dev/null || { echo "Önce shared-mime-info paketini kurun."; exit 1; }
  [ "$(getconf LONG_BIT)" = 64 ]
  case "$(uname -m)" in
    x86_64) cpu=amd64; sha=bdfaa5a7a3a3522a9ca8541ca5d9f4389a0f9f479092e398cc244cccd527323e ;;
    aarch64) cpu=arm64; sha=1ea6b35c278d1bd824f76ee5e9d398ad30df68419b202479c4c19da8da5c71e9 ;;
    *) echo "Bu işlemci için hazır paket yok." >&2; exit 1 ;;
  esac
  work=$(mktemp -d "$HOME/.udfora-install.XXXXXXXX")
  trap 'rm -rf -- "$work"' EXIT
  cd "$work"
  base=https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1
  pkg="udfora-0.1.0-beta.1-linux-$cpu.tar.gz"
  curl -q --proto '=https' --proto-redir '=https' -fL -o "$pkg" "$base/$pkg"
  printf '%s  %s\n' "$sha" "$pkg" | sha256sum --check -
  tar -xzf "$pkg"
  "./${pkg%.tar.gz}/install.sh"
)
```

</details>

## Geliştiriciler için

Udfora’nın yerel Iced arayüzü, komut satırı ve dosya yöneticisi aynı Rust dönüşüm motorunu kullanır.

[Derleme ve komutlar](docs/DEVELOPMENT.md) · [Mimari](docs/ARCHITECTURE.md) · [Biçimlerin teknik sınırları](docs/DEVELOPMENT.md#conversion-and-limitations) · [Testler](docs/TESTING.md) · [Sürüm notları](docs/RELEASE-NOTES.md)

## Lisans ve katkı

Udfora [GNU GPL sürüm 3 veya sonrası](LICENSE) kapsamında, garanti verilmeksizin sunulur. Önceki lisans hakları ve [üçüncü taraf bildirimleri](THIRD-PARTY-NOTICES.md) korunur.

[Bu sürümün Linux ve Windows kaynak kodu](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-windows-source.tar.gz) · [Katkı rehberi](CONTRIBUTING.md) · [Güvenlik sorununu özel olarak bildirin](SECURITY.md)
