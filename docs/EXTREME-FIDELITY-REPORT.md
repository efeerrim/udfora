# Udfora Extreme Document Fidelity Stress Test Report (Phase 03 Prerequisite)

> Historical baseline collected before the Phase 03 fixes. Use [the current results](PHASE-03.md) for mode choices, exit codes, image budgets and live verification.


**Date**: 2026-12-25  
**Binary Tested**: `udfora 0.1.0` (`--release`, Linux x86_64)  
**Official UYAP Verification Environment**: Official **UYAP Document Editor v5.4.20** (`uyapeditor_5.4.20_amd64.deb`, OpenJDK `1.8.0_242`, default official launcher heap **`-Xmx200m`** from `dokuman.sh`, isolated `xvfb-run` sandbox in `/tmp/udfora-uyap-sandbox/phase03-stress`). Zero real patient records or confidential legal files were used.

---

## 1. Test Corpus Coverage (27 Conversion Runs + 10 Live Official UYAP `-Xmx200m` Runs)

### Publicly Licensed Real-World Documents (11 files, external to git repo)
- **Mozilla PDF.js (Apache-2.0)**: `pdfjs_tracemonkey_14p.pdf` (14 pages, 2-column academic PLDI paper with code listings, state-machine diagrams, tables, footnotes, accented author names).
- **Apache POI (Apache-2.0)**: 8 real-world Word DOCX fixtures (`poi_charts_tables.docx`, `poi_headers_footers.docx`, `poi_issue_51265_1/2/3.docx` up to 529 KB with 11 embedded photos/GIFs, `poi_Bug51170.docx` with embedded `.pdf` media, `poi_bug59058.docx` wide multi-column tables, `poi_bug65649.docx` 474 KB >200k XML nodes).
- **LibreOffice (MPL-2.0)**: `lo_nested_table.docx`, `lo_complex_borders.docx`.

### Independent Synthetic Extreme Corpus (All 18 Stress Dimensions)
- **`extreme_10p_bilirkisi.docx` & `.pdf` (16 pages)**: Dense Turkish legal/bilirkişi report, 7.5pt small text, 5 fonts, 400+ cell multi-page table, `colSpan=5`, `rowSpan=3`, nested table, colored thick/double/dashed borders, navy shaded header with white text, cell icon PNG, beside-text & behind-text floating images, 2400×1600 high-res JPEG photo, chart PNG, OMML formula, headers/footers/footnotes/page numbers, 2-column section, mixed portrait+landscape sections.
- **`extreme_mixed_scanned_digital.pdf` (17 pages)**: Ghostscript-merged 16 digital pages + 1 pure scanned image-only exhibit page.
- **`extreme_30p_medical.docx` & `.pdf` (30 pages)**: 360+ dense 8pt biochemistry rows + charts + Turkish text.
- **`extreme_50p_dense.docx` & `.pdf` (50 pages)**: 600+ rows + charts.
- **`extreme_100p_scale.docx` & `.pdf` (100 pages)**: 1,200+ rows + 10 charts.

---

## 2. Conversion Matrix & Resource Measurements (Baseline Pre-Fix)

| Job | Mode | RC | Time | Peak RSS | UDF Size | `content.xml` | Text / TR / Borders / Images |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `extreme_10p_docx_editable` (16p) | Editable | 0 | 51 ms | 12.8 MB | 168 KB | 506 KB | 100% / OK / OK / 5/5 |
| `extreme_10p_docx_visual` (16p, 120 DPI) | Visual | 0 | 2,358 ms | 230.4 MB | 3,455 KB | 4,854 KB | 16/16 pages |
| `extreme_10p_pdf_editable` (16p) | Editable | 0 | 41 ms | 13.1 MB | 12.7 KB | 157 KB | 3344/3344 TR vs `pdftotext` |
| `extreme_10p_pdf_visual` (16p, 120 DPI) | Visual | 0 | 623 ms | 46.7 MB | 3,455 KB | 4,854 KB | 16/16 pages |
| `mixed_17p_pdf_editable` (17p) | Editable | 0 | 31 ms | 9.3 MB | 6.6 KB | 70 KB | 99.1% vs `pdftotext` (**BUG: passed w/ missing scanned p.17**) |
| `mixed_17p_pdf_visual` (17p, 120 DPI) | Visual | 0 | 687 ms | 44.3 MB | 3,474 KB | 4,886 KB | 17/17 pages |
| `tracemonkey_14p_editable` (14p) | Editable | 0 | 60 ms | 11.9 MB | 28.2 KB | 85.8 KB | 97.2% vs `pdftotext` (3 accented chars lost in `lopdf`) |
| `tracemonkey_14p_visual` (14p, 120 DPI) | Visual | 0 | 1,057 ms | 66.6 MB | 5,647 KB | 8,035 KB | 14/14 pages |
| `medical_30p_docx_editable` (30p) | Editable | 0 | 78 ms | 19.5 MB | 36.9 KB | 719 KB | 100% / 1395 TR / OK / 3/3 |
| `medical_30p_docx_visual` (30p, 110 DPI) | Visual | 0 | 2,669 ms | 220.2 MB | 2,829 KB | 4,197 KB | 30/30 pages |
| `medical_30p_pdf_editable` (30p) | Editable | 0 | 82 ms | 20.7 MB | 19.4 KB | 266 KB | 99.5% vs `pdftotext` (1395/1395 TR) |
| `medical_30p_pdf_visual` (30p, 110 DPI) | Visual | 0 | 671 ms | 45.1 MB | 2,829 KB | 4,197 KB | 30/30 pages |
| `dense_50p_docx_editable` (50p) | Editable | 0 | 100 ms | 27.5 MB | 60.6 KB | 1,197 KB | 100% / OK / OK / 5/5 |
| `dense_50p_pdf_visual` (50p, 100 DPI) | Visual | 0 | 1,045 ms | 63.7 MB | 4,115 KB | 6,066 KB | 50/50 pages (**OOM in UYAP `-Xmx200m`!**) |
| `scale_100p_docx_editable` (100p) | Editable | 0 | 248 ms | 49.4 MB | 119 KB | 2,393 KB | 100% / 4643 TR / OK / 10/10 |
| `scale_100p_pdf_editable` (100p) | Editable | 0 | 224 ms | 51.0 MB | 60.9 KB | 891 KB | 99.5% vs `pdftotext` (4643/4643 TR) |
| `scale_100p_pdf_visual` (100p, 96 DPI) | Visual | 0 | 1,858 ms | 96.8 MB | 7,812 KB | 11,526 KB | 100/100 pages (**OOM in UYAP `-Xmx200m`!**) |
| `pub_poi_bug59058.docx` | Editable | **3** | 117 ms | 20.9 MB | blocked | — | **BUG: integer `columnSpans` rounded to 459 > 451.3 pt** |
| `pub_poi_Bug51170.docx` | Editable | **3** | 39 ms | 7.4 MB | blocked | — | **GAP: embedded `word/media/image1.pdf` media rejected** |
| `pub_poi_bug65649.docx` | Editable | **1** | 136 ms | 64.2 MB | blocked | — | **BUG: >200k XML node cap & wrong exit code (1 vs 5)** |
| `pub_poi_issue_51265_3.docx` | Editable | 0 | 287 ms | 16.3 MB | 1,506 KB | 2,005 KB | 11/11 images (**VISUAL BUG: 3 side-by-side photos clipped right margin in UYAP!**) |

---

## 3. Official UYAP Document Editor v5.4.20 (`-Xmx200m` Default Heap) Verification Results

| Document | Pages | Mode | UDF Size | Decoded Java `BufferedImage` Heap | Official UYAP `-Xmx200m` Result |
| --- | --- | --- | --- | --- | --- |
| `extreme_10p_docx_editable.udf` | 16p | Editable | 168 KB | ~17 MB | **PASS (0 stderr bytes)** — Visual bugs caught below |
| `extreme_10p_docx_visual.udf` | 16p | Visual (120 DPI) | 3.45 MB | ~89 MB | **PASS (0 stderr bytes)** — Floating/shaded/math/2-col exact |
| `tracemonkey_14p_visual.udf` | 14p | Visual (120 DPI) | 5.65 MB | ~75 MB | **PASS (0 stderr bytes)** — 2-col diagrams razor-sharp |
| `medical_30p_docx_editable.udf` | 30p | Editable | 37 KB | ~4.5 MB | **PASS (0 stderr bytes)** |
| `medical_30p_pdf_visual.udf` | 30p | Visual (110 DPI) | 2.83 MB | ~141 MB | **PASS (0 stderr bytes)** (near heap ceiling!) |
| `dense_50p_docx_editable.udf` | 50p | Editable | 61 KB | ~7.5 MB | **PASS (0 stderr bytes)** |
| `dense_50p_pdf_visual.udf` | 50p | Visual (100 DPI) | 4.12 MB | **~193 MB** | **FAIL: `OutOfMemoryError: Java heap space` (`DataBufferByte`)** |
| `scale_100p_docx_editable.udf` | 100p | Editable | 119 KB | ~15 MB | **PASS (0 stderr bytes)** — All 100p tables/borders crisp |
| `scale_100p_pdf_visual.udf` | 100p | Visual (96 DPI) | 7.81 MB | **~356 MB** | **FAIL: `OutOfMemoryError: Java heap space` (`DataBufferByte`)** |
| `pub_poi_issue_51265_3.udf` | Real POI | Editable | 1.51 MB | ~12 MB | **PASS (0 stderr bytes)** — Caught right-margin multi-image clip |

---

## 4. Root-Cause Defects Discovered & Fixed in Phase 03

1. **Official UYAP `-Xmx200m` JVM Heap OOM on 50–100p Visual UDFs**: UYAP decodes every `<image>` simultaneously into uncompressed `BufferedImage` buffers. **Fixes**: (a) encode opaque rendered pages as 24-bit RGB PNG (25% smaller Java `DataBufferByte` than RGBA); (b) compute estimated UYAP JVM image heap in `udfora-validate` and fail-closed with `validate.uyap_jvm_heap_exceeded` when decoded heap exceeds the empirical safe limit (`125 MiB`); (c) adaptive DPI sizing option for visual mode without silently splitting files.
2. **Side-by-Side Inline Image Right-Margin Clipping (`pub_poi_issue_51265_3.udf`)**: UYAP Editor v5.4.20 does not wrap multiple inline `<image>` elements in a single paragraph across lines, clipping the 3rd photo beyond the right margin. **Fix**: Track horizontal line width across inline images in `udfora-udf::writer` and insert a soft line break (`\n`) before any image that would overflow `max_width_pt`.
3. **White Text Becoming Invisible on Dark Shaded Table Headers (`extreme_10p_bilirkisi.docx`)**: Because UYAP v5.4.20 ignores cell background shading (`background`/`fillColor`), white text (`#FFFFFF`) on dark navy (`#1E4E79`) headers renders white-on-white. **Fix**: Detect light foreground (`luminance > 0.72`) inside dark-background cells (`luminance < 0.45`), remap to `Color::BLACK`, and emit `udf.light_text_on_unshaded_cell_remapped`.
4. **Integer `columnSpans` Rounding Overflow (`pub_poi_bug59058.docx`)**: Scaling + clamping + rounding individual column widths pushed a 15-column table to `459 pt > 451.3 pt`. **Fix**: Post-rounding integer budget adjustment guarantees `sum(columnSpans) <= printable_w.floor()`.
5. **Embedded PDF Vector Media in DOCX (`pub_poi_Bug51170.docx`)**: macOS Word/Pages embeds `word/media/image1.pdf`. **Fix**: Detect `%PDF-` in `docx.rs::load_image_part` and rasterize page 1 offline via `HayroPdfRenderer` into PNG.
6. **XML Node Limit Too Tight (`pub_poi_bug65649.docx`)**: Raised `max_xml_nodes` from `200,000` to `1,000,000` and mapped XML limit errors to `CoreError::SecurityLimitExceeded` (exit code `5`).
7. **Mixed Scanned+Digital PDF Silent Pass (`mixed_17p_pdf_editable`)**: Upgraded `pdf.mixed_scanned_pages` / `pdf.page_image_only` to `DiagnosticSeverity::Error` (`Fidelity`) so partial-scan loss is blocked fail-closed unless Visual mode is selected, and added `/Subtype /Form` XObject recursion + image-drop diagnostics on text pages.
8. **Phase 02 Security Audit Criticals (`C1`, `C2`, `C3`, `H1–H7`)**: Hardened `--allow-degraded` (never bypasses `Structure` or `Security` errors), hardened LibreOffice subprocess (pre-validate DOCX via `SafeZipArchive` + `roxmltree`, macro-disable + link-block `registrymodifications.xcu`, percent-encoded `file://` URI, env/proxy containment, hard timeout + kill), fixed middle-column `try_lower_simple_rowspan_table`, replaced regex/substring validator with `roxmltree` AST validation, fixed unbounded `lopdf::get_page_content`, and fixed non-BMP / duplicated-text fidelity blind spots.

---

## 5. Confirmed UYAP v5.4.20 Format Limitations (Cannot Be Solved in Editable XML)

1. **`rowSpan` Nested Subtable 50/50 Width Split**: Live probe (`probe_p3.png`) proved UYAP v5.4.20's Swing `TableView` splits rows containing `colspan > 1` + nested tables proportionally by physical `<cell>` count rather than outer `columnSpans`. Recommend Visual Preservation for complex vertically-merged tables.
2. **Cell Background Shading & `borderStyle-double`**: Ignored / unsupported in v5.4.20.
3. **Floating / Behind-Text Image Coordinates & Multi-Column Sections & Repeating `<w:tblHeader/>`**: No native UDF 1.8 representation; preserved faithfully in Visual Preservation mode.
4. **Non-BMP Unicode (Emoji)**: Rejected by v5.4.20 JDOM (`0xd83d is not a legal XML character`); cannot be stored raw in Editable XML. Sanitization to `?` is strictly flagged as fidelity loss (never silently treated as lossless).
5. **Official `mediaSizeName` Codes** (extracted from `tr.com.havelsan.uyap.system.editor.common.text.gs`): `"1"`=A4, `"2"`=A5, `"3"`=Letter, `"4"`=JIS B5, `"5"`=Legal, `"7"`=C5, `"8"`=#10 Envelope, `"9"`=DL. **ISO A3 is absent** in v5.4.20.
6. **Native Hyperlinks**: Confirmed `urlLinkData` attribute on `<content>` opens cleanly with `0` stderr bytes (`probe_p3.png`).
7. **Default `-Xmx200m` JVM Heap**: Limits single-file visual-mode UDFs to ~125 MiB of decoded `BufferedImage` pixel buffers (~30–40 pages at 100–110 DPI RGB, or fewer at 150–300 DPI). Never silently split a document into multiple UDFs without user approval.
