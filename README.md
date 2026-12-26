# Udfora

**[Türkçe](README.tr.md) · [English guide](docs/USAGE-EN.md) · [Installation](docs/PLATFORM-INTEGRATION.md) · [Beta notes](docs/RELEASE-NOTES.md)**

Udfora converts documents into unsigned UYAP `.udf` files on your computer. Select files in your file manager, choose **Convert to UDF**, and look beside the originals for the results. The native Iced desktop application and the command-line program use the same Rust engine. Conversion works offline without an account, telemetry or a resident service.

**v0.1.0-beta.1** is an unsigned local candidate. It has not been published. Start with synthetic material. Before filing or signing, open the individual result in the official UYAP Document Editor and compare page order, amounts, tables, small print and images against the original. Udfora neither authenticates nor transfers existing signatures. See [the offline signing procedure](docs/SIGNING.md).

## Install and try it

| Target | Local package and file-manager setup |
| --- | --- |
| [Linux](docs/LINUX.md) | Open the RPM on Fedora or the DEB on Ubuntu, Debian or Mint with the system package manager and enable the commands in Settings, or use the per-user archive. Dolphin, Nautilus, Nemo, Thunar and Caja have separate launchers. |
| [Windows](packaging/windows/README.md) | Use the per-user installer or extract the portable ZIP. On Windows 11 choose **Show more options**. Actual Explorer testing remains open. |
| [macOS](packaging/macos/README.md) | The universal DMG contains Apple Silicon and Intel builds. Apple Silicon and the Automator actions were exercised. Intel and visible Finder menus need testing. Gatekeeper rejected this unsigned package. Keep protections enabled. |

After installation, enable the file-manager commands in **Settings** if needed. Try a short, synthetic document first. Keep system security protections enabled. The [manual checks](docs/IMZA-DENEMESI.md) use a synthetic DOCX and a separately saved copy.

Use **Settings** to choose language, theme, initial mode, output folder, image quality and queue size. The file-manager commands work with the main window closed and always use Auto. **Convert to UDF and Open** sends a checked file to the selected UDF viewer. If opening fails, the saved result remains available. Choose **Open With** to configure your viewer.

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
| HEIC, HEIF | — | Optional `heic` feature | One still HEVC photo. Local test packages omit the decoder pending distribution review. |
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
