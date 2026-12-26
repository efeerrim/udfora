<img align="right" width="82" height="82" src="packaging/assets/udfora.png" alt="">

# Udfora

**[Türkçe kullanım](README.tr.md) · [Download v0.1.0-beta.1](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.1) · [First conversion](docs/USAGE-EN.md) · [GPL-3.0-or-later](LICENSE)**

Convert documents to unsigned UYAP `.udf` files on your own computer. Select one or more files, right-click **Convert to UDF** and find the results next to the originals. The file-manager commands work with the Udfora window closed.

- **Offline by design.** No account, telemetry, document upload or background service.
- **16 input families.** Auto checks whether editable content can be preserved, considers page images for complex layouts and stops if required checks fail.
- **One Rust engine** powers the native Iced desktop app, CLI and context menus. Udfora checks the archive, XML, text positions and document model before writing. It leaves source files intact.

> [!IMPORTANT]
> Udfora is an independent open-source project. It is not a product of Türkiye’s Ministry of Justice or UYAP and has no official certification. **Before signing or submitting any document**, compare every page, number, table and image with the original in the official UYAP Document Editor. Udfora does not sign documents or transfer existing signatures. Physical signature verification is pending.

## Install and try it

All packages are **unsigned**. Experimental targets still need real-device checks. Do not disable system security controls. Start with a synthetic file. [Installation instructions](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/INSTALL.txt) · [SHA-256 checksums](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/SHA256SUMS) · [Release notes](docs/RELEASE-NOTES.md)

| System | Package | x64 | ARM64 |
| --- | --- | --- | --- |
| Ubuntu, Debian, Mint | DEB | [amd64](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.deb) | [arm64](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-arm64.deb) · Experimental |
| Fedora | RPM | [x86_64](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-x86_64.rpm) | [aarch64](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-aarch64.rpm) · Experimental |
| Linux | Per-user archive | [tar.gz](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.tar.gz) | [tar.gz](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-arm64.tar.gz) · Experimental |
| Windows 10 / 11 | Installer | [EXE](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-x86_64-setup-unsigned.exe) · Experimental | [EXE](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-aarch64-setup-unsigned.exe) · Experimental |
| Windows 10 / 11 | Portable | [ZIP](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-x86_64-portable-unsigned.zip) · Experimental | [ZIP](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-aarch64-portable-unsigned.zip) · Experimental |

- [Linux](docs/LINUX.md) · Open your distribution's package, then select **Settings → Context menu**. The per-user installer registers the actions during setup. Dolphin, Nautilus, Nemo, Thunar and Caja use different menus.
- [Windows](packaging/windows/README.md) · Use the per-user installer, or extract the entire ZIP and open `udfora-desktop.exe`. Look under **Show more options** on Windows 11.
- [macOS](packaging/macos/README.md) · Source support remains in the project. This beta excludes the DMG pending [redistribution review](docs/LICENSING.md#sdk-derived-files).

**Convert to UDF and Open** asks the configured viewer to open a checked copy. A viewer failure leaves the saved file in place. Use **Open With** to configure your viewer. A file with the same name is protected by default. Some Office layouts require a separate local [LibreOffice](docs/LOCAL-RENDERING.md) installation.

[Matching Linux and Windows source with offline dependencies](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-windows-source.tar.gz) · [Build instructions](docs/DISTRIBUTION.md#offline-reconstruction) · [Third-party notices](THIRD-PARTY-NOTICES.md)

## Conversion and limitations

**Auto** tries to retain editable content and gives a reason for its choice. It can select page images for complex material or decline a document it cannot safely convert. Explicit modes stay fixed. **Editable** preserves supported text and tables, with possible changes to layout. **Visual Preservation** stores pages as images. Their text cannot be edited or searched. The adaptive resolution limit starts at 150 DPI. For long documents the renderer can use lossless PNG bands to preserve more detail within the editor's memory budget.

| Source | Editable | Visual Preservation | Check especially |
| --- | --- | --- | --- |
| DOCX, ODT, RTF, HTML | Built in | LibreOffice | Floating objects, headers, equations, tables, fonts and remote resources |
| DOC, XLS | LibreOffice | LibreOffice | Import filters and saved field or cell values |
| XLSX, ODS | Built in | LibreOffice | Saved values, labels, decimal separators and print areas |
| PDF | Text layer | Built in | No OCR or reconstruction of table cells. Forms, hidden or overlapping text and uncertain reading order can block conversion. |
| TXT | Built in | — | Plain text has no fixed page layout. |
| PNG, JPEG, TIFF, BMP, WebP | — | Built in | Static images and multipage TIFF. Check scaling and orientation. |
| HEIC, HEIF | — | Optional `heic` feature | One still HEVC photo. Beta packages omit the decoder pending distribution review. |
| Apple Pages | — | Embedded PDF only | Explicit Visual required. A Quick Look preview can be stale or incomplete. Auto refuses it. |

The default build and all beta packages have 16 input families, including conditional paths. The optional HEVC feature adds a seventeenth. Use `udfora formats` for current availability. Office layout uses a separately installed [LibreOffice](docs/LOCAL-RENDERING.md) in a temporary profile. Udfora never downloads a missing component. The desktop preview estimates layout. The [independent audit](docs/PHASE-03-AUDIT.md) and [earlier device checks](docs/PHASE-05.md) describe measured limits, including page shifts in editable expert reports.

### When to stop

Check the source print preview before converting a document with a full-page photo. A header or footer may crop it even if the frame fits the page margins. Udfora checks supported inline pictures in the local printout and can decline the conversion. Do not rely on an editable copy for identical pagination. Review individual decimals and page boundaries in the official editor. [Print test](docs/PRINT-CHECK.md) · [Signing test](docs/IMZA-DENEMESI.md)

## Build and run

Use Rust 1.92 or newer. The [CI file](.github/workflows/ci.yml) lists Linux build dependencies. Fetch the locked build dependencies once on a development machine. Use the same feature flags for both executables.

```sh
cargo fetch --locked
cargo build --frozen --release --no-default-features -p udfora-cli -p udfora-desktop
# Linux or macOS
./target/release/udfora-desktop
# Windows
# .\target\release\udfora-desktop.exe
```

Skip `cargo fetch` in the matching offline source archive. In a full development checkout, opt into `--features heic` only after reviewing [codec terms](docs/DEPENDENCIES.md#5-heic-distribution). Build only `udfora-cli` for headless use. For software drawing on Linux, developers can run `ICED_BACKEND=tiny-skia ./target/release/udfora-desktop`. For a local package use the [build and verification guide](docs/DISTRIBUTION.md).

### CLI examples

From the directory containing the CLI, use `./udfora` on Linux and macOS or `.\udfora.exe` on Windows.

```sh
./udfora --lang en formats
./udfora recommend report.docx
./udfora convert report.docx
./udfora convert scan.pdf --mode visual --output scan.udf
./udfora --json convert folder --recursive --output-dir converted --jobs 2
./udfora validate scan.udf
./udfora --json inspect scan.udf
```

A collision leaves the existing file intact. The optional CLI flag `--force` replaces an existing output while protecting the source. Keep CLI reports private because interactive output can name documents. For a known fidelity error, only a deliberate explicit-mode review with `--allow-degraded` may save a degraded copy. A single such copy returns 3 and cannot be auto-opened. Auto rejects degraded copies. Security errors, structural errors or a missing fidelity comparison always block writing. A batch with a failure returns 10. Check each outcome before relying on the batch.

## Development and license

- [Release checks](docs/DISTRIBUTION.md), [license review](docs/LICENSING.md) and [package decisions](LICENSES/third-party/ASSESSMENT.tsv)
- [Contribution guide](CONTRIBUTING.md), [engineering guide](AGENTS.md), [test tiers](docs/TESTING.md) and [security policy](SECURITY.md)
- [Architecture](docs/ARCHITECTURE.md), [UDF technical specification](docs/UDF-SPECIFICATION.md), [compatibility lab](tests/compatibility/README.md) and [regressions](tests/regression/README.md)
- [Desktop design and shortcuts](docs/DESIGN.md), [file-manager integration](docs/PLATFORM-INTEGRATION.md) and [dependencies](docs/DEPENDENCIES.md)

Udfora's original code and design are licensed under the [GNU GPL version 3 or later](LICENSE), without warranty. Keep [NOTICE](NOTICE), [third-party notices](THIRD-PARTY-NOTICES.md) and the [matching source](docs/LICENSING.md) with the appropriate distribution. Earlier Apache-2.0 grants and third-party rights remain in effect.
