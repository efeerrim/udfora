# Windows cihaz kontrolü · Windows device check

`v0.1.0-beta.1` · `Udfora-Windows-checks-0.1.0-beta.1.zip` · Windows 10 / 11 · x64 / ARM64

**Durum / Status** — Test bekliyor / Awaiting a real device.

## Türkçe

Bir deneme hesabı kullanın. Tüm örnekler sentetiktir. İşlem sonunda yalnız kendi oluşturduğunuz kopyaları kaldırın. Formda kullanıcı adı, bilgisayar adı, dosya yolu, PIN veya sertifika bilgisi bulunmasın. Hiçbir örneği imzalamayın ya da göndermeyin.

1. **Ayarlar → Sistem → Hakkında** bölümünden sürüm ve işlemciyi belirleyin. 64 bit Intel/AMD için `x86_64`, ARM64 için `aarch64` etiketli kurucuyu kullanın. Kaynağı veya özeti doğrulanmayan dosyayı çalıştırmayın. Özel paketler imzasızdır. SmartScreen, uygulama denetimi veya kurum politikası engel olursa korumaları değiştirmeden durun.
2. Menü seçiliyken kurun. Başlat'tan Udfora'yı açın. Türkçe ve İngilizce etiketlere, sistem temasına, ekran ölçeğine, klavye ile dosya seçmeye ve varsa LibreOffice algılamasına bakın. `plain.docx` kopyasını **Otomatik** ile dönüştürün. Tek sayfada **İş sözleşmesi** olmalı. Udfora'yı kapatın.
3. **Dosya Gezgini** içinde iki sentetik TXT örneğini yeni bir klasöre kopyalayın. Birlikte seçip **UDF'ye dönüştür** komutunu çalıştırın. Windows 11'de **Daha fazla seçenek göster** içindedir. Her kaynak korunmalı, iki ayrı UDF oluşturulmalı. Kaynakları tek tek de deneyin. Aynı isimle tekrar çalıştırınca eski UDF'ler değişmemeli.
4. Yeni bir klasörde aynı çifti **UDF'ye dönüştür ve aç** ile deneyin. UYAP ilişkisi varsa her iki belgeyi kontrol edin. Biri **72.8**, diğeri **77.7 mg/dL** içermeli. İlişki yoksa çıktılar korunmalı ve açma sorunu bildirilmeli. İlişkiyi test için değiştirmeyin. Editör varsa `stamp.pdf` ve `brief.docx` için de kaynak ve çıktı sayfalarını karşılaştırın.
5. Destekliyorsa 260 karakteri aşan bir klasörde tekrarlayın. Kısa yol, uzun yol, CLI ve Explorer sonuçlarını ayrı kaydedin. Politika engelini aşmaya çalışmayın. Kurucuyu yeniden çalıştırın, yinelenen menü olmadığını denetleyin. Kaldırınca menüler, kısayollar ve süreçler temizlenmeli. Kaynaklar ve UDF'ler kalmalı.
6. Kurucusuz ZIP'i ayrı, boş bir klasöre çıkarın. `udfora-desktop.exe` dosyasını açın. Sağ tık menüsünü **Ayarlar** üzerinden ekleyip deneyin ve klasörü taşımadan önce yine buradan kaldırın. Sonuçları işletim sistemi, işlemci ve paket başına ayrı kaydedin.

## English

Use a disposable account and synthetic copies. Record OS version, CPU, package digest and results only. Keep personal paths, identity details and credentials out of evidence. Never sign or send the samples.

1. Choose the matching x64 or ARM64 package. Verify provenance and checksums. Stop if SmartScreen, Smart App Control or policy blocks the unsigned build.
2. Install per user. Open the Start shortcut, check both languages, theme, scaling, keyboard file selection and installed Office detection. Convert a copy of `plain.docx` with Auto. Check one editable page reading **İş sözleşmesi**. Exit Udfora.
3. In Explorer, test each TXT separately and then both in an empty folder. On Windows 11 use **Show more options**. Verify originals, two UDFs, collision refusal on repeat and process exit. The primary Windows 11 menu is outside this package.
4. Use **Convert to UDF and Open** on a fresh pair. Verify both decimal values and any configured UYAP handoff. With no association, check the opening warning and the saved files. Leave user associations unchanged. Compare the PDF and DOCX samples with the editor when available.
5. Try paths beyond 260 characters where allowed. Record Explorer, CLI and OS policy independently. Reinstall and check for duplicate verbs. After uninstall, verify removal of shortcuts, processes and commands and continued availability of documents.
6. Test the portable ZIP separately. Add and remove the commands in Settings before moving or deleting the test extraction.

**For maintainers only.** The accompanying [packaging guide](README.md) describes the optional PowerShell tests. `test-install.ps1` performs real changes in a disposable Windows account. `test-menu.ps1` uses an in-memory registry. `test-conversion.ps1` checks the CLI in a temporary folder. Test Windows 10 and 11 separately. Record the OS build and how many items were selected. Mark any inaccessible scenario as untested.
