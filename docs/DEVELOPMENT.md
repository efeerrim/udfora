# Udfora development guide

[Başlangıç](../README.md) · [English overview](../README.en.md) · [Architecture](ARCHITECTURE.md) · [Testing](TESTING.md)

The native Iced app, file-manager commands and command-line interface use the same Rust engine. For the published beta, use the [corresponding Linux and Windows source](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-windows-source.tar.gz) and [offline build instructions](DISTRIBUTION.md#offline-reconstruction). The default branch also contains subsequent documentation and artwork changes.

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

The default build and all beta packages have 16 input families, including conditional paths. The optional HEVC feature adds a seventeenth. Use `udfora formats` for current availability. Office layout uses a separately installed [LibreOffice](LOCAL-RENDERING.md) in a temporary profile. Udfora never downloads a missing component. The desktop preview estimates layout. The [independent audit](PHASE-03-AUDIT.md) and [earlier device checks](PHASE-05.md) describe measured limits, including page shifts in editable expert reports.

### When to stop

Check the source print preview before converting a document with a full-page photo. A header or footer may crop it even if the frame fits the page margins. Udfora checks supported inline pictures in the local printout and can decline the conversion. Do not rely on an editable copy for identical pagination. Review individual decimals and page boundaries in the official editor. [Print test](PRINT-CHECK.md) · [Signing test](IMZA-DENEMESI.md)

## Build and run

Use Rust 1.92 or newer. The [CI file](../.github/workflows/ci.yml) lists Linux build dependencies. Fetch the locked build dependencies once on a development machine. Use the same feature flags for both executables.

```sh
cargo fetch --locked
cargo build --frozen --release --no-default-features -p udfora-cli -p udfora-desktop
# Linux or macOS
./target/release/udfora-desktop
```

Skip `cargo fetch` in the matching offline source archive. In a full development checkout, opt into `--features heic` only after reviewing [codec terms](DEPENDENCIES.md#5-heic-distribution). Build only `udfora-cli` for headless use. For software drawing on Linux, developers can run `ICED_BACKEND=tiny-skia ./target/release/udfora-desktop`. For a local package use the [build and verification guide](DISTRIBUTION.md).

### CLI examples

From the directory containing the CLI, use `./udfora` on Linux and macOS.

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

## Project artwork and screenshots

The [SVG mark](../packaging/assets/udfora.svg) is the source for the [512 px desktop icon](../packaging/assets/udfora.png), [Windows icon](../packaging/assets/udfora.ico) and [Mac icon](../packaging/assets/udfora.icns). Render each size from the vector. The shipped beta predates these artwork changes.

The [light](brand/banner-light.svg) and [dark](brand/banner-dark.svg) banners use outlined lettering. The [social preview](brand/social-preview.svg) uses Inter with a sans-serif fallback. Render the [1280 × 640 PNG](brand/social-preview.png) with `rsvg-convert docs/brand/social-preview.svg -o docs/brand/social-preview.png` from the repository root with Inter installed.

The screenshots show the released Linux app and a fictional document. The single-play clips show actual Thunar actions on [Pardus](LINUX.md#pardus-252). Reduced-motion readers get a still of the same menu. Use only a temporary profile, a synthetic document and a neutral path for replacement images. Keep the exact source-package allowlist in sync.

## Development and license

- [Release checks](DISTRIBUTION.md), [license review](LICENSING.md) and [package decisions](../LICENSES/third-party/ASSESSMENT.tsv)
- [Contribution guide](../CONTRIBUTING.md), [engineering guide](../AGENTS.md), [test tiers](TESTING.md) and [security policy](../SECURITY.md)
- [Architecture](ARCHITECTURE.md), [UDF technical specification](UDF-SPECIFICATION.md), [compatibility lab](../tests/compatibility/README.md) and [regressions](../tests/regression/README.md)
- [Desktop design and shortcuts](DESIGN.md), [file-manager integration](PLATFORM-INTEGRATION.md) and [dependencies](DEPENDENCIES.md)

Udfora's original code and design are licensed under the [GNU GPL version 3 or later](../LICENSE), without warranty. Keep [NOTICE](../NOTICE), [third-party notices](../THIRD-PARTY-NOTICES.md) and the [matching source](LICENSING.md) with the appropriate distribution. Earlier Apache-2.0 grants and third-party rights remain in effect.
