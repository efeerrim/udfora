# Regression Test Registry

Every discovered conversion or validation defect MUST have a permanent synthetic regression test before being marked resolved.

## Phase 01 Regressions (`golden_and_regression.rs`, `security_and_malformed.rs`)

1. **CDATA closing sequence (`]]>`) in legal text** — safely split across adjacent CDATA sections.
2. **Stray text in DOCX `w:vMerge` continuation cells** — appended to origin cell instead of dropped.
3. **Mid-surrogate UTF-16 offset slicing** — rejected by `udfora-udf` and `udfora-validate`.
4. **Signed source UDF derivative stripping** — `sign.sgn` and `uyapdogrulamakodu` never transferred.
5. **Scanned PDF silent mode-switch prevention** — `--mode editable` on image-only PDF fails explicitly.
6. **Table cell `<w:tcPr>` false-positive unsupported warning** — eliminated spurious `docx.unsupported_block`.

## Phase 02 Regressions (`phase02_fidelity_regressions.rs`, `cli_e2e.rs`, unit suites)

7. **Defect 1 — Missing table borders (`TableGrid`, `borderSpec=31`, float `columnSpans` NPE)** — resolves `w:tblStyle="TableGrid"`, emits `borderSpec="31"` (fixes Phase 01 missing left border `15`), integer-only `columnSpans`, `borderStyle-plain` mapping for `double`.
8. **Defect 2 — Lost table sections (`rowSpan`, `w:sdt`, `mc:AlternateContent`, footnotes, text boxes)** — lowers `row_span > 1` to nested 1-col subtable (eliminates v5.4.20 cell shift), parses `w:sdt`, strictly picks ONE `mc:AlternateContent` branch, appends `word/footnotes.xml`, extracts `w:txbxContent`.
9. **Defect 3 — Text touching cell borders** — enforces minimum `3/2/2/2 pt` paragraph indent/spacing padding inside every table cell even when DOCX omits `w:tblCellMar`.
10. **Defect 4 — Missing, overflowing, cropped, rotated, or transparent images** — tests `a:srcRect` crop, `a:xfrm` 90° rotation + dimension swap, transparent alpha PNG inside narrow table cell (scaled to column width), and EXIF orientation via `image 0.25`.
11. **Fail-closed output gating** — missing embedded media part emits `Error` diagnostic, blocks `convert_file` (`ConvertError::ValidationFailed`), exits CLI with code `3`, and writes no broken `.udf` archive.
12. **Non-BMP emoji sanitization & footer `PAGE` field** — sanitizes `U+1F4CB` (`📋`) to `?` (preventing JDOM `"Dosya açılamadı!"`) and maps footer `PAGE` instruction to `pageNumber-spec="BSP32_40"`.
13. **PDF tabular/column geometry detection & corruption handling** — detects multi-column `Tm` baselines & stroked table rects and rejects truncated/corrupt PDFs.
14. **CLI hygiene & privacy** — `--colophon` completely removed (exit code 2), missing subcommand rejected (exit code 2), `inspect` redacts `documentproperties.xml` values unless `--show-xml` is passed.
15. **Security hardening** — aggregate ZIP-bomb ratio guard (fleet of small zero entries), sticky `DiagnosticCollector` blocking error tracking across truncation, `compare_png_images` dimension/alloc limits, ordered LCS text comparison, per-char Turkish histogram (excluding ASCII `'I'`), per-cell border-edge count, missing-fidelity fail-closed gate.

## Phase 03

The workspace test target [phase03_media.rs](../../crates/udfora-convert/tests/phase03_media.rs) includes [media.rs](media.rs) directly. Synthetic cases exercise raster input and page boundaries, full Pages PDF previews versus thumbnails, remote HTML image loss, visible content and Turkish entities, odd-length UTF-16, decoded image budgets, header stamps and vertical merge advice.

The converter's [integration tests](../../crates/udfora-convert/tests/) also cover late scanned pages, explicit versus automatic choice, cancellation, truncated diagnostics, saved spreadsheet values, mixed table edges, XML span errors, unrenderable symbols, inactive macros and external references. [The live report](../../docs/PHASE-03.md) separates failures of the source model, editor rendering and the lab itself.


The Unix staging tests in [external_renderer.rs](../../crates/udfora-convert/src/external_renderer.rs) assert owner-only directory and working-copy permissions at creation, refuse replacing a staged input and protect unrelated directories with similar names during stale cleanup. The 100-page synthetic PDF regression checks the entire visual pipeline, indexed PNG storage, all 99 page breaks and the decoded image estimate.

The HEIF cases in [media.rs](media.rs) use [synthetic 96 × 64 images](../fixtures/README.md) to check orientation, colors, alpha compositing, thumbnail selection, byte and pixel limits, incomplete files and refusal of collections and sequences. Run `cargo test --locked -p udfora-convert --test phase03_media heif`, then repeat with `--no-default-features` before the filter to check the decoder-free path. CLI and desktop tests exercise discovery and preview behavior for each build.

## Independent Phase 03 audit

- [audit.rs](audit.rs) is compiled by the engine regression target. It covers note references, DOCX style relationships, measured table spacing and header roles, page boundary placement, missing source parts, image identity, PDF annotations, vector marks, reading order, visibility of digits, explicit mode selection and automatic refusals.
- [spreadsheet.rs](spreadsheet.rs) runs in the XLSX integration target. It tests cell identity, missing and external pictures, and the interaction between labels and uncached formulas. The Unix [renderer tests](../../crates/udfora-convert/tests/local_renderer.rs) include [print.rs](print.rs) to compare narrow and wide printouts, rounding and calculated values with the hardened profile enabled. [ods.rs](ods.rs) checks stored formula results and flags text spanning blank cells.
- [media.rs](media.rs) rejects animated images and checks unique page markers, corners and order after decoding each of 100 UDF images. GUI page checks are a separate step in the [conversion audit](../../docs/PHASE-03-AUDIT.md).
- CLI tests separate conversion, opening, notification fallback and batch status. The validation suite requires a completed fidelity comparison even for a degraded review copy.

## Phase 04

- [DOCX layout](docx04.rs) checks fractional font sizes, actual line width, section-specific print limits and deterministic ZIP creator attributes. [Local print tests](print.rs) use a wide picture and a fitting control. A confirmed crop must refuse Auto even with degraded output requested and when the diagnostic display is full.
- [Visual conversion](visual04.rs) checks exact DPI requests and loss of footer placement despite identical image bytes. [Rendering tests](compact.rs) cover lossless colors, content near edges, white gaps and actual image memory.
- [CLI](cli04.rs) and [desktop](desktop04.rs) exercise default mode, refusal, cancellation, collisions, saved-output changes and preference handling. See the [platform tests](../../crates/udfora-platform/tests) for Unicode arguments, menu ownership and descriptor behavior.
- Run the appropriate [tier](../../docs/TESTING.md). New platform packages use the path-remapping build wrapper and [binary fixture checks](../../scripts/check-package-privacy.sh).

## Beta

[Printed symbols](print_glyph.rs) cover a locally generated PDF with a correct Unicode mapping and a missing printed symbol. Controls keep unused mappings and direct PDF imports separate.
