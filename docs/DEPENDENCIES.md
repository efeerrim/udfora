# Dependency and License Evaluation

The workspace uses **GPL-3.0-or-later**. See [licensing](LICENSING.md) and [third-party notices](../THIRD-PARTY-NOTICES.md). Review licenses, actual embedded resources, source availability and external components separately. Cargo metadata and Cargo.lock agreed on 530 packages before the migration, including nine workspace members, 25 direct and 496 other external package versions. The audit matched all 521 cached archives to the lockfile. No locked package declaration required selecting GPL-2.0-only or AGPL. For self_cell choose Apache-2.0 and for r-efi choose MIT. Review every future change to that inventory.

After migration the lockfile and full Cargo metadata contain **532 package versions**, including 26 direct and 497 indirect external versions. The notice generator checks all 523 external archive digests. The extra packages are the Windows-only Job Object helper and `dunce` (CC0-1.0 OR MIT-0 OR Apache-2.0) used by the ShellExecute feature. Build, development and optional crates are included. A particular executable contains a smaller selection. Compare the target-specific trees with actual imports before distribution.

## 1. Selected Dependencies

| Crate | Version | License | Purpose | Rationale |
| --- | --- | --- | --- | --- |
| `zip` | `9.10` (`default-features = false`, `features = ["deflate"]`) | MIT | Safe ZIP reading & deterministic writing for UDF and DOCX | Minimal feature set; wrapped by `udfora_core::SafeZipArchive` with EOCD precheck, duplicate detection, overlapping-stream detection, and aggregate ratio bomb guards. |
| `roxmltree` | `0.21` | MIT OR Apache-2.0 | Read-only XML parsing for UDF & DOCX OOXML | Zero-copy DOM, `allow_dtd: false` XXE immunity, explicit depth & node bounds. |
| `quick-xml` | `0.43` | MIT | Streaming XML writer for UDF serialization | Safe attribute/text escaping with zero reflection bloat. |
| `encoding_rs` | `0.8` | (Apache-2.0 OR MIT) AND BSD-3-Clause | Decoding legacy `windows-1254` / `ISO-8859-9` UDF XML | Industry-standard WHATWG Encoding implementation. |
| `base64` | `0.23` | MIT OR Apache-2.0 | Encoding/decoding embedded UDF `imageData` | Standard, audited, zero-unsafe Base64 engine. |
| `image` | `0.25` (PNG, JPEG, GIF, BMP, WebP) | MIT OR Apache-2.0 | Bounded image header checks, EXIF orientation, crop/rotate/flip, PNG encoding | Strict `image::Limits` before decode; preserves PNG/JPEG untouched when no transform is required. |
| `zune-heic` | `0.5.3` | MIT OR Apache-2.0 OR Zlib | Optional still HEVC photo decoder | Software decoding with default crate features disabled. See the distribution notes below. |
| `sha2` | `0.10` | MIT OR Apache-2.0 | Image deduplication, notice checks and pre-open verification | The CLI and UI compare the on-disk file against the validated bytes before requesting an opener. |
| `unicode-normalization` | `0.1` | (MIT OR Apache-2.0) AND Unicode-3.0 | NFC integrity & Turkish diacritic histogram validation | Catches combining-mark / NFC vs NFD mismatches. |
| `hayro` | `0.10` | Apache-2.0 OR MIT | Pure-Rust CPU PDF page rasterization (`udfora-render`) | `#![forbid(unsafe_code)]`, wrapped in `catch_unwind` with dimension/pixel/budget caps and periodic `RenderCache` reset. |
| `lopdf` | `0.48` | MIT | Pure-Rust PDF object/text/geometry inspection (`LoadOptions` bounded) | Detects encryption, `/AcroForm`, `/Annots`, `/CropBox`, `/Rotate`, image-only pages, and tabular/column geometry. |
| `serde` / `serde_json` | `1.0` | MIT OR Apache-2.0 | Structured diagnostics, inspection output, and JSON CLI reports | Standard Rust serialization ecosystem (pruned from crates that do not need them). |
| `thiserror` | `2.0` | MIT OR Apache-2.0 | Strongly typed library errors | Zero-cost ergonomic error enums. |
| `tempfile` | `3.27` | MIT OR Apache-2.0 | Isolated temp files, atomic writes, and isolated LibreOffice profiles for office import and visual mode | Guaranteed cleanup on drop with private permissions. |
| `clap` | `4.6` | MIT OR Apache-2.0 | CLI argument parsing in `udfora-cli` | Standard Rust CLI parser with explicit exit codes. |
| `iced` | `0.14` (`tokio`, `advanced-shaping`; default `wgpu` + `tiny-skia`) | MIT | Native cross-platform GUI in `udfora-desktop` | Page previews use `image-without-codecs` and the advanced widget API. Software rendering remains available with `ICED_BACKEND=tiny-skia`. |
| `rfd` | `0.18` | MIT | Native OS file picker dialogs | Uses native Win32/Cocoa/XDG Portal dialogs without WebView/Electron. |
| `open` | `5.4` | MIT | Request the chosen UDF handler or open a directory | [ShellExecute](https://docs.rs/open/latest/open/fn.that_detached.html) on Windows avoids putting the document path into PowerShell code. |
| `job-limits` | `0.1.0` | MIT OR Apache-2.0 | [Windows job limits](https://docs.rs/job-limits/0.1.0/job_limits/) for office export | Guard-based cleanup, per-process memory bound. See [process limits](LOCAL-RENDERING.md) for attachment timing. |
| `proptest` (dev) | `1.12` | MIT OR Apache-2.0 | Property-based testing for UTF-16 offset mapping | Catches Unicode slicing edge cases. |
| `cfb` | `0.17` | MIT | OLE2 stream inspection | Distinguishes Word and Excel binary documents from unrelated containers. |
| `ctrlc` | `3.5` | MIT OR Apache-2.0 | CLI interruption | Signals the shared cancellation flag. |
| `rustix` | `1.1` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Unix child process cleanup | Terminates an isolated process group without workspace unsafe code. |
| `tiff` | `0.9` | MIT | Multipage TIFF input | Explicit per-frame and document bounds. |
| `png` | `0.18` | MIT OR Apache-2.0 | Indexed PNG serialization | Reduces estimated decoded memory on long page-image documents. |

Turkish emoji short names in `emoji_tr.rs` are derived from Unicode CLDR annotations. Retain the [Unicode License v3 and copyright notice](../LICENSES/Unicode-3.0.txt) when distributing the data. Include dependency notices and review the exact locked dependency inventory for each packaged platform.

## 2. PDF Rendering Backend Comparison (`hayro` vs `pdfium-render`)

| Criterion | `hayro 0.10` (Selected) | `pdfium-render` + PDFium (Deferred Option) |
| --- | --- | --- |
| License | Apache-2.0 OR MIT | Crate MIT/Apache-2.0; PDFium binary BSD-3-Clause |
| Safety | Pure Rust, `#![forbid(unsafe_code)]`, panic-guarded | C++ native library via FFI |
| Complex PDF Fidelity | Good for standard text, vectors, embedded images, Turkish fonts; edge-case gaps possible on complex shading/JPX/form appearances | Requires comparison with the same documents |
| Packaging & Cross-Platform | Single static binary, zero extra shared libraries | Requires a separately reviewed `.dll`/`.dylib`/`.so` per target OS/arch |
| Architecture Fit | Behind `udfora_render::PdfRenderer` trait | Can be added behind an opt-in Cargo feature without altering callers |

## 3. Optional office renderer

LibreOffice is invoked as a separately installed application for Visual Office, HTML and RTF conversions and for both modes on legacy DOC and XLS. The office program, the UYAP Editor and their fonts are not bundled. See [local rendering](LOCAL-RENDERING.md) for the selection, isolation and distribution decision. Any future redistribution of LibreOffice requires separate review of its MPL-2.0 and third-party component notices, source obligations and platform packaging.

## 4. Renderer decision after migration

Keep Hayro for now. Its software renderer already works in the measured conversion path. No comparative evidence shows that changing engines resolves the editor's heap limit or Word pagination. A replacement needs the same fixtures, memory, pixel, malformed-input and packaging checks.

The renderer preserves exact RGB colors. It uses lossless indexed PNG only for a band or page with at most 256 distinct colors. It may retry a lower adaptive resolution after a resource-limit failure. It does not silently select a JPEG encoder for photos. A requested exact resolution can be refused under the existing limits. These choices target the measured Java heap and avoid unexpected color reduction in charts and small figures.

| Candidate | Integration and distribution decision |
| --- | --- |
| [Poppler](https://poppler.freedesktop.org/) | The inspected Ubuntu libpoppler134 24.02.0 copyright file offers GPL v2 or v3 for the core, with later contributions under v2 or later. GPLv3 offers a possible common version. Verify every included file and optional codec for the selected build. Do not promise later-version rights for a v3-only component. Linking requires a matching source and notices review. A separately installed executable needs process isolation and its own distribution analysis. |
| [MuPDF](https://github.com/ArtifexSoftware/mupdf/blob/master/COPYING) | [Artifex](https://artifex.com/blog/pymupdf-acquired-by-artifex) offers AGPL and commercial terms. For AGPLv3, analyze GPL §13 and the combined program's obligations. No commercial grant assumed. No linked or bundled edition selected. |
| [PDFium](https://pdfium.googlesource.com/pdfium/+/main/LICENSE) | Permissive top-level terms still require a pinned native build, bundled component and font notices, a native update path and review of optional features such as JavaScript. No prebuilt binary selected. |
| [LibreOffice](https://www.libreoffice.org/about-us/licenses/) | Host application for office layout, invoked in an isolated profile. Its MPL and component-specific terms, including any copyleft libraries, require review if redistributed. No office suite or personal profile is copied. |
| System printing or browser engines | Depend on host layout or active-content support. They do not establish deterministic offline equivalence across systems. |

Other exclusions
- **`saidsurucu/UDF-Toolkit`**: Not reused due to missing OSS license.
- **Official UYAP Editor binaries**: Test-sandbox only (local synthetic evidence); **never** bundled, redistributed, or required at runtime.

## 5. HEIC distribution

The opt-in `heic` development feature uses [zune-heic](https://docs.rs/zune-heic/latest/zune_heic/) with its own Rust software decoder. The locked `zune-heic` 0.5.3, `zune-inflate` 0.2.56 and `zune-isobmff` 0.5.0 manifests each offer MIT, Apache-2.0 or Zlib. The AGPL/commercial `heic` crate was excluded. The Ubuntu `heif-enc` and `heif-convert` utilities were used in the test lab to produce synthetic inputs and independent pixel references. Udfora neither links nor invokes those tools.

The [decoder author's patent notice](https://docs.rs/zune-heic/0.5.3/zune_heic/#patents) separates code permission from HEVC rights. HEIF is a container. This decoder handles a single still HEVC image. Check intended territories, distribution and use with appropriate advice before shipping it. See [Access Advance](https://accessadvance.com/hevc-advance-patent-pool-general-pool-terms/) and [Via LA](https://www.via-la.com/licensing-programs/hevc-vvc/). No patent permission or royalty determination is claimed.

The default and every beta binary omit this decoder. The menu and picker omit these formats and direct attempts receive a localized explanation. The project keeps the opt-in manifests, lock entries and five synthetic test files. The Linux and Windows offline source omits the decoder archive. On the full development tree only, use `cargo build --locked --release --workspace --features heic` after review. Verify both executables with `cargo tree -p udfora-cli -p udfora-desktop --locked --no-default-features` and check `udfora formats`. An existing local image editor can export a separate lossless PNG for conversion. Compare orientation, dimensions and colors with the original.
