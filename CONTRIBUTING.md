# Contributing to Udfora

Start with [the engineering guide](AGENTS.md), [architecture](docs/ARCHITECTURE.md) and [security policy](SECURITY.md). Issues and pull requests are public. Use synthetic material and remove private information before posting. For security concerns use the private channel in the security policy.

1. Reproduce a specific issue with synthetic inputs. Capture expected content from the source separately from the UDF read-back. Verify that unrelated files and existing outputs remain unchanged. Preserve both positive and negative cases.
2. Keep conversion in Rust, the GUI in Iced and platform-specific actions outside the engine. Supply Turkish and English strings. Keep accessibility, keyboard use and software rendering working. Never execute embedded scripts or fetch document resources.
3. Add a focused regression under `tests/regression/` and include it from a crate's test target. Run `scripts/check.sh fast udfora-convert --test phase03_engine_regressions` or the appropriate crate and test. Run `scripts/check.sh full` before review. Reserve [EXTENDED](docs/TESTING.md) for significant engine changes and release candidates.
4. Describe the affected mode, what you measured and what you could not verify. A generated file, a passing parser test and an observation in the official editor are separate results. For a platform change, report the OS and architecture and distinguish cross-compilation, emulation and native use.
5. Contribute work you can license under [GPL-3.0-or-later](LICENSE). Keep third-party attribution and document provenance, upstream versions, features, patents and required license texts. Explain dependency additions and check Cargo.lock, [deny.toml](deny.toml) and the [distribution checklist](docs/LICENSING.md).
6. Keep comparison archives, captures, documents, credentials, device paths and signing material out of contributions. Share only redacted summaries. Never post a private security problem publicly.

## Release changes

Keep the target version in sync with the Windows manifest. Use [the packaging guide](docs/DISTRIBUTION.md) to verify binary inputs, the source manifest, the signed-off scope of each third-party grant and the SHA-256 files. Keep generated packages and local proofs outside Git. A local package or a passing job does not authorize distribution.

## Türkçe

Issue ve katkı içerikleri herkese açıktır. Değişikliği sentetik bir örnek ve hedefli regresyon testiyle gösterin. Kaynak içerik doğruluğunu, UDF yapısını ve resmî editör görüntüsünü ayrı değerlendirin. Arayüz metinlerini iki dilde hazırlayın. Yeni bağımlılıklarda kökeni, lisansları ve dağıtım koşullarını belirtin. İnceleme öncesi FULL denetimini çalıştırın. Hasta bilgileri, dava belgeleri, özel yollar, karşılaştırma arşivleri ve imzalama bilgileri depoya girmemeli.
