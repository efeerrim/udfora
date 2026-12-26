# Security and privacy · Güvenlik ve gizlilik

## Reporting privately

Report a security problem through [GitHub’s private reporting form](https://github.com/efeerrim/udfora/security/advisories/new). Sign in to GitHub to use this channel. If it is unavailable, request a private channel without disclosing the problem. Keep details out of public issues and pull requests.

Include the version or package hash, operating system, conversion mode, which check failed, and the smallest **synthetic** input that illustrates the unexpected behavior. Explain whether a file was written or opened. Omit real documents, patient data, legal details, full paths, XML dumps, PINs, certificates, keys and credentials. Default issue templates are for ordinary problems only.

## Scope of v0.1.0-beta.1

- Keep packages, matching source and checksums from the same verified origin. A checksum detects changes and cannot authenticate the publisher. Respect OS warnings, Gatekeeper, SmartScreen and local policy. Stop if your administrator blocks the package.
- There is no public stable release or support commitment yet. Test changes on synthetic files first. Keep the operating system, official editor, fonts and optional LibreOffice installation current.
- The converters work locally. They have no telemetry, updater or document upload service. Build tools can acquire dependencies. A file manager or viewer you choose may have its own recent-file history, network behavior or sync settings. Select a local directory outside synced storage for sensitive documents.
- The engine limits input, expansion, images and diagnostics. It refuses structural and security failures even with review flags. It cannot certify medical values, legal validity, exact pagination, digital signatures or the completeness of unsupported formats.
- Auto makes a new copy. Existing output is protected unless replacement was requested explicitly. The CLI's ordinary output and JSON may identify files. Treat them as private. File-manager messages omit names. `inspect --show-xml` deliberately displays document contents. Never attach that output to a report.
- External rendering prepares a restricted working copy and a temporary profile. Read [isolation and limits](docs/LOCAL-RENDERING.md). Use verified OS isolation for sensitive work. An emergency shutdown can leave temporary files. Encrypted local storage helps protect them. Routine cleanup cannot guarantee physical erasure.
- A conversion produces an unsigned document. Check the original, every page and the final edited document before using the [official signing workflow](docs/SIGNING.md).

## Türkçe

Güvenlik sorunlarını GitHub'da oturum açıp [özel bildirim formuyla](https://github.com/efeerrim/udfora/security/advisories/new) iletin. Böyle bir kanal yoksa olayın ayrıntılarını yazmadan özel iletişim isteyin. Sürüm, platform, kullanılan mod, beklenen sonuç ve sentetik örnek yeterlidir. Gerçek dosya, kişisel bilgi, dosya yolu, günlük, PIN veya anahtar paylaşmayın.

Bu geliştirme sürümünü önce sentetik belgelerle deneyin. Hassas belgelerde yerel, eşitlenmeyen bir klasör kullanın. Komut satırı çıktısı dosya adları, XML dökümü belge içeriği taşıyabilir. LibreOffice gereken işlerde [yalıtım koşullarını](docs/LOCAL-RENDERING.md) inceleyin. Açma ve imzalama ayrı uygulamada yapılır. İmzalamadan önce her sayfayı ve özellikle ölçüm değerlerini kaynakla karşılaştırın.
