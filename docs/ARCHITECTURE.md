# Udfora Architecture and Decision Records

## 1. Workspace Topology

Udfora is structured as a 9-crate Rust workspace with strict unidirectional layering:

```text
udfora-core              Shared types, magic-byte format detection, SafeZipArchive, SecurityLimits,
  │                      atomic file writing, structured diagnostics, TR/EN localization
  ├── udfora-document    Format-independent Intermediate Representation (IR) and model invariants
  │      ├── udfora-udf       UDF archive reader, inspector, UTF-16 offset engine, XML serializer
  │      ├── udfora-render    Pure-Rust PDF rasterization (hayro) and image comparison utilities
  │      └── udfora-validate  Structural validator (ZIP/XML/UTF-16/Unicode/tables/images) &
  │             │             Fidelity verifier (source IR vs round-tripped UDF IR)
  │             └── udfora-convert   Format parsers, local mode recommendation, Office &
  │                                  PDF rendering, layout analysis and validation gate
  └── udfora-platform    OS file-open helper and file-manager context menu generators (no daemon)
         ├── udfora-cli       Headless CLI, batch scheduling, reports and menus
         └── udfora-desktop   Native Iced 0.14 GUI (wgpu + tiny-skia fallback)
```

### Hard Architectural Boundaries

1. **Core engine isolation**: `udfora-core`, `udfora-document`, `udfora-udf`, `udfora-render`, `udfora-validate`, and `udfora-convert` MUST NOT depend on `iced`, `rfd`, `open`, or any OS-specific file manager APIs.
2. **Shared engine guarantee**: `udfora-cli` and `udfora-desktop` call the exact same `udfora_convert::convert_file` / `udfora_validate::validate_file` / `udfora_udf::inspect_file` entrypoints.
3. **No background daemon**: OS context menus invoke `udfora-cli` directly on demand and exit immediately upon completion.
4. **Offline & zero telemetry**: No HTTP client crates or network calls exist anywhere in the conversion or desktop dependency tree.

---

## 2. Architectural Decision Records (ADRs)

### ADR-001: Keep All 9 Logical Crates With Clear Acyclic Boundaries

- **Context**: The Phase 01 brief proposed 9 crates while permitting consolidation of empty crates.
- **Decision**: Retain all 9 crates because each owns a distinct compile boundary and dependency policy (e.g., `udfora-document` has zero I/O or XML dependencies; `udfora-render` isolates heavy rasterizer dependencies like `hayro`/`vello_cpu`; `udfora-platform` isolates OS APIs; `udfora-desktop` isolates `iced` and GPU/windowing deps so `udfora-cli` stays lean and headless).
- **Consequences**: Slightly more `Cargo.toml` manifests, rewarded by clean dependency audits, fast incremental tests on core crates, and impossible accidental coupling between Iced and the converter.

### ADR-002: Custom Hardened OOXML Parser Over `SafeZipArchive` + `roxmltree`

- **Context**: DOCX conversion requires preserving tables, merged cells (`gridSpan`/`vMerge`), per-cell borders, cell padding, embedded images, headers/footers, page geometry, and reporting every unsupported feature without silent loss.
- **Decision**: Implement `udfora-convert::parsers::docx` directly on `udfora_core::SafeZipArchive` + `roxmltree` instead of `docx-rs`.
- **Rationale**:
  - Guarantees ZIP bomb, decompression ratio, entry count, and path traversal checks BEFORE any XML parsing occurs.
  - Guarantees XXE immunity (`roxmltree` forbids DTDs/entities).
  - Surfaces every unrecognized OOXML tag as an explicit diagnostic instead of silently discarding content.
  - Supports external relationship blocking (`TargetMode="External"` images/templates are rejected and reported).

### ADR-003: Pure-Rust PDF Rasterization via `hayro` With Pluggable Backend Trait

- **Context**: Visual preservation mode for PDF requires high-fidelity page-to-image rendering under Apache-2.0 compatible licensing without bundling GPL/AGPL libraries (`poppler`, `mupdf`).
- **Decision**: Use `hayro` 0.10 (`Apache-2.0 OR MIT`, `#![forbid(unsafe_code)]`) as the Phase 01 pure-Rust CPU rasterizer behind a `PdfRenderer` trait in `udfora-render`, paired with `lopdf` (`MIT`) for PDF text/structure inspection.
- **Rationale**: Zero C/C++ build complexity, identical behavior across Windows/macOS/Linux, zero native DLL packaging friction in Phase 01. If Phase 02 UYAP/PDF stress testing reveals PDFs `hayro` cannot rasterize faithfully (e.g., complex transparency groups), `pdfium-render` can be added as an opt-in backend implementing the exact same trait.

### ADR-004: Strict Separation of Structural Validity, Model Fidelity, and Visual Verification

- **Context**: A ZIP archive with valid `content.xml` can still have broken Turkish text, missing table borders, clipped images, or misrendered pages in UYAP Editor.
- **Decision**: `udfora-validate` returns three explicit, independent statuses:
  1. `structural`: Archive, XML, schema, UTF-16 offset bounds, Unicode, table grid, and image payload checks.
  2. `fidelity`: Source-vs-output comparison (text preservation, Turkish characters, table dimensions/merges/borders, image count/bounds, margins).
  3. `visual`: Pixel comparison status — explicitly `Unavailable` when an official UYAP Editor renderer is absent, never falsely marked `Passed`.

### ADR-005: Explicit Conversion Modes — Never Silently Fall Back

- **Context**: Scanned PDFs contain no extractable text layer; editable mode cannot extract text from pure raster scans without OCR.
- **Decision**: `ConversionMode::Editable` on a scanned/image-only PDF fails with a structured error (`EditableModeRequiresTextLayer`) instructing the user to select `ConversionMode::VisualPreservation` explicitly. Likewise, `ConversionMode::VisualPreservation` always emits explicit diagnostics noting loss of editability/searchability and pending official UYAP Editor verification.

### ADR-006 — Use the conversion pipeline to inform Auto

The format registry in `udfora-convert::recommend` describes both mode support and the local rendering requirement. For eligible formats the recommender probes Editable in memory. It uses actual diagnostics, including scans late in a PDF, and reuses the result when Auto selects Editable. Users choosing a mode explicitly bypass the automatic selection. Both CLI and desktop use the same conversion and recommendation functions.

### ADR-007 — Validate at the write boundary

`convert_bytes_with_hint` returns the intermediate model and candidate bytes for inspection, including rejected candidates. In-memory success alone does not authorize a write. `ConversionResult::ensure_writable` checks the validation report and sticky error flags that survive diagnostic truncation. Only a fidelity failure is eligible for explicit degraded review. Disk conversions check cancellation immediately before `udfora_core::write_atomic`. A batch limits concurrent files and reports each result independently.

### ADR-008 — Budget for decoded page images

The ZIP size is a poor predictor of editor memory use. For adaptive PDF rendering, use page area to target 80 MiB of decoded RGB data, with a floor of 72 DPI. If the conservative resolution falls below 96 DPI, first try a higher-resolution pass up to 96 DPI with lossless segmentation. A limit failure permits a retry at the conservative resolution. Other failures stop the conversion. The final estimate above 96 MiB triggers a fidelity error. A caller selecting exact DPI disables this negotiation. See [measurements and limitations](PHASE-04.md).

### ADR-009 — Keep preview separate from verification

The desktop owns page navigation, zoom, side-by-side presentation and preview caching. Its local layout is an approximation. The engine independently reports structural validity, model retention and visual verification. A successful preview or a prior lab run does not upgrade the verification state for a new file. [Local rendering](LOCAL-RENDERING.md) covers process isolation, resource limits and portability.

### ADR-010 — Treat the input and the rendered page as separate evidence

The [independent audit](PHASE-03-AUDIT.md) found losses that a round trip through the intermediate model alone could never reveal. A parser can already have omitted a picture, interpreted a hidden digit as visible or put a result under the wrong column before serialization starts. For that reason:

- Explicit Editable and Visual choices stay fixed. Auto may reuse the editable trial, switch to a page image with a warning or refuse to write. A risky fallback needs a separate user decision. Auto does not honor degraded writes.
- Missing source parts, unverifiable active annotations and broken page streams can stop both modes. PDF extraction checks graphics, glyph position, color, opacity, clipping, reading order and known missing appearances. These checks are conservative and incomplete.
- When a DOCX body includes retained inline pictures, check the exported page boundaries and rectangular clipping paths against the transformed image corners. The nominal section margins alone miss footer clipping. Keep the 0.5 pt coordinate tolerance, distinguish a missing image from a measured crop and retain intentional clipping on direct PDF inputs. See [the D16 control](PHASE-05.md).
- During spreadsheet printing, compare cell label words with the intermediate PDF as well as checking clip regions. A missing formula result and a wrapping risk together block the automatic choice. An explicit Visual request still has to pass the print check.
- Page breaks and image order are compared across serialization. The official editor's line breaking, rendering and actual page count are tested separately in the isolated lab. Visual verification in the application stays unavailable without that external observation.

### ADR-011 — Preserve the samples and measure the rendered page

The renderer can represent a page as full-width PNG bands separated by white space. White rows are identified across the entire scanline. A band with up to 256 distinct RGB colors can use an exact indexed PNG. All other bands use RGB. A single resolution per document simplifies verification of order and physical dimensions. Source text size and image detail remain independent of encoding. The conversion result records the actual DPI. It can exceed the preliminary RGB recommendation. Validation separately compares ordering, image bytes, display sizes, alignment and paragraph spacing. A platform-independent ZIP creator field avoids byte differences across Windows and Unix.

### ADR-012 — Separate work, persistence and viewing

The CLI, shell commands and Iced jobs call the same conversion code. The UI stores a small private preferences file without a document list. Shell commands use Auto and preserve the source folder regardless of those preferences. The engine validates the candidate before atomic publication. The front ends retain a digest in memory and compare it to the saved file before handoff. A change invalidates the desktop result and preview. The OS still receives a pathname, so concurrent replacement during handoff cannot be ruled out. A successful handoff establishes only that the request was accepted. Signing occurs separately in the official application.
