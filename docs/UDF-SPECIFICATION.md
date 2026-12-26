# UYAP UDF Technical Specification (Udfora Reference)

This reference combines official editor observations with Udfora implementation decisions. See [Phase 03](PHASE-03.md), [independent review](PHASE-03-AUDIT.md) and [Phase 04](PHASE-04.md) for the scope of each check.  
Last verified against official UYAP Document Editor GUI: **2026-12-26** (isolated Linux `xvfb-run` test sandbox running official `uyapeditor_5.4.20_amd64.deb` downloaded from `https://rayp.adalet.gov.tr/resimler/2/dosya/uyapeditor_5.4.20_amd64.zip`, SHA-256 `5a31393af180723c8dff1e88e58c34ba5a5f85e43c197d0e05048de3b96a059f`, OpenJDK 1.8.0_242; never bundled with Udfora).

This document separates **Confirmed Behavior (Live Verified)**, **Workarounds Verified**, and **Remaining Unresolved Questions**.

---

## 1. Evidence Policy & Existing Open-Source Evaluation

Türkiye's Ministry of Justice does not publish an official public XSD or formal specification for `.udf`. Phase 01 surveyed existing open-source references (`mobinova/udf`, MIT; `talhaorak/uyap-dilekce-kit`, MIT; `saidsurucu/UDF-Toolkit`, no license / not reused). Phase 02 verified the actual official **UYAP Document Editor v5.4.20** (`tr.com.havelsan.uyap.system.editor.common.WPAppManager`) directly via controlled synthetic probes, reference save-backs (`official_ref.udf`, `official_table2.udf`, `official_vmerge.udf`, `official_split.udf`, `official_pagebreak_only.udf`, `official_pagenum_only.udf`), JAR string inspection, and full Udfora CLI outputs.

---

## 2. Editor observations and current workarounds

### 2.1 Container & Root Structure

- **Writer convention.** The ZIP central directory declares the Unix host system on all targets. This normalizes a host byte that used to differ in Windows builds with identical XML. This convention is a reproducibility choice. No editor requirement on this byte has been established.

- `.udf` is a flat Deflate-compressed ZIP archive with mandatory root `content.xml`, optional `documentproperties.xml`, and optional `sign.sgn` (PKCS#7/CAdES).
- Root `<template format_id="1.8">` with `<content><![CDATA[...]]></content>`, `<properties><pageFormat .../></properties>`, `<elements resolver="hvl-default">`, `<styles>`.
- Official v5.4.20 `default` style includes `foreground="-13421773"`.
- Udfora **never** copies `sign.sgn` or `uyapdogrulamakodu`. E-signature cryptographic signing cannot be tested headlessly without a qualified smart card/mobile signature token.

### 2.2 Text Offsets, Non-BMP Characters & Turkish Diacritics (Resolves Q1 & Q10)

- Offsets (`startOffset`, `length`) count **UTF-16 code units** (Java `String` indexing).
- **Non-BMP characters (above `U+FFFF`, e.g., emoji `📋` `U+1F4CB`) are REJECTED by UYAP v5.4.20's JDOM parser** (`0xd83d is not a legal XML character`), causing `"Dosya açılamadı!"`. For compatible letters Udfora uses a readable equivalent. For known emoji it uses the Turkish CLDR short name, for example `[pano]`, with a fidelity warning. Unrecognized supplementary characters become explicit code points such as `[U+20BB7]` with the blocking fidelity error `udf.non_bmp_chars_replaced`. Restricted controls are removed and reported. Offsets refer to the text actually written. A transcription cannot preserve the original glyph.
- Turkish diacritics (`ç ğ ı İ ö ş ü Ç Ğ Ö Ş Ü`) render cleanly in UYAP v5.4.20 (sandbox font fallback rendered via Alegreya/Liberation).

### 2.3 Tables, `columnSpans`, `borderSpec`, Styles & Cell Padding (Resolves Q2, Q3, Q4, Q5)

1. **`columnSpans` MUST be integers (`"180,260"`)**: Float strings like `"150.0,300.0"` crash UYAP Editor v5.4.20 with `NullPointerException` at `tr.com.havelsan.uyap.system.editor.common.text.hj.getScrollableTracksViewportWidth`. Udfora strictly emits integer `columnSpans`.
2. **`borderSpec` 5-bit mask (visually proven in `probe_borderspec_iso.png` & `probe_borderspec_verify.png`)**:
   - `bit 0 (1)`: enable flag (`borderSpec="1"` = **no borders**; when bit 0 is `0`, UYAP draws **all 4 sides**).
   - `bit 1 (2)`: **TOP** (`spec=3`).
   - `bit 2 (4)`: **RIGHT** (`spec=5`).
   - `bit 3 (8)`: **BOTTOM** (`spec=9`).
   - `bit 4 (16)`: **LEFT** (`spec=17`).
   - All 4 sides = **`31`** (`1|2|4|8|16`). Top+Bottom = `11`. Left+Right = `21`. (Phase 01's `15` caused a **missing left border**.)
   - **Important border ownership behavior**: Because neighboring cells render their own facing edge, a cell requesting `borderSpec="11"` (top+bottom only) next to a cell with `borderSpec="31"` still displays the neighbor's vertical border line along the shared seam.
3. **Valid `borderStyle` enum** (extracted from `editor_lib*.jar`):
   - Supported ONLY: `borderStyle-plain`, `borderStyle-dashed`, `borderStyle-dotted`, `borderStyle-dottedDashed`.
   - `borderStyle-double` does NOT exist in v5.4.20; Udfora maps `Double` to `borderStyle-plain` with `udf.double_border_mapped_to_plain`.
4. **Cell padding & shading**:
   - XML attributes `leftInset`, `rightInset`, `topInset`, `bottomInset`, and `cellPadding` are **ignored** by v5.4.20.
   - **Verified workaround**: Udfora emulates padding with paragraph `LeftIndent`, `RightIndent`, `SpaceAbove` and `SpaceBelow` inside `<cell>` (`udf.cell_padding_emulated`). The writer uses 3/2/2/2 pt only for missing left, right, top and bottom values. It applies the vertical allowances once per cell. A final text paragraph above a visible bottom rule can receive 2 pt clearance (`udf.cell_border_clearance`). In the 8 pt test, smaller values left some descenders touching the rule. Borderless cells retain explicit zeroes. A large paragraph terminator can increase row height even though it has no visible glyph. See the [controlled trials](PHASE-03-AUDIT.md).
   - Neither `fillColor`, `background`, nor `bgColor` rendered visible cell background shading in v5.4.20.
5. **Merged cells (`colspan` vs `rowspan`) & nested tables**:
   - Lowercase **`colspan`** works natively (verified in `uyap_editable_p1.png`).
   - Both `rowspan="2"` AND `rowSpan="2"` **corrupt row layout** in v5.4.20 (subsequent rows shift left). Official UI's "Hücreleri Birleştir" flattens cells.
   - **Current workaround.** A nested table can render, but the editor can assign very different widths to nested columns. Udfora keeps the rectangular grid, places content in the top cell and leaves the intermediate horizontal edges open in continuation cells (`udf.vertical_merge_split`). The output contains separate editable cells. The validator reports that change and still checks the other table rows, borders and content. Genuine source subtables are handled separately.

6. **Table headings.** The writer distinguishes `rowType="headerRow"` from `dataRow` and checks that role on read-back. On the tested multipage tables the editor did not repeat the heading across automatic breaks. Preserve the role, report the limitation and inspect each continuation.

### 2.4 Page Breaks, Footers, Page Numbers, Line Spacing & Lists

- **Page break** (verified from official `official_pagebreak_only.udf` & `uyap_editable_p1.png`):
  `<page-break><paragraph><content startOffset="..." length="1"/></paragraph></page-break>` renders the native blue dashed `Sayfa Sonu` separator.
- **Long documents.** The Linux display trials recorded extra blue labels even with 99 real separators in a 100-page document. Rendering the same bytes with Java XRender off removed the extra labels. This identifies a display dependency on the tested host. Printed output and other platforms remain unverified.
- **Footer page numbers** (verified from official `official_pagenum_only.udf`):
  `<footer pageNumber-spec="BSP32_40" color-boundary="-1" pageNumber-color="-16777216" pageNumber-fontFace="Arial" pageNumber-fontSize="11" pageNumber-foreStr="" pageNumber-pageStartNumStr="">...</footer>`.
- **`LineSpacing`**: Java Swing extra-spacing factor (`multiplier - 1.0`).
- **Orientation**: `paperOrientation="1"` = Portrait, `"0"` = Landscape.
- **Font `size`**. In the D16 first paragraph, 5.4.20 rendered `7.5`, `8.0` and `12` identically. Writing integer `8` changed the actual line breaks. Integer values avoid this observed fallback. Exact fractional point layout remains unverified.
- **List constants** (from JARs): `BULLET_TYPE_{ARROW,DIAMOND,DIAMOND_2,ELLIPSE,RECTANGLE,RECTANGLE_D,TRIANGLE}` and `NUMBER_TYPE_{NUMBER_DOT,NUMBER_DOT_2,NUMBER_DOT_3,NUMBER_PARANTHESE,NUMBER_PARANTHESE_2,NUMBER_D_PARANTHESE,NUMBER_TRE,CHAR_SMALL_*,CHAR_BIG_*,ROMAN_SMALL_*,ROMAN_BIG_*}`.

### 2.5 Embedded Images & Visual Preservation Mode (Resolves Q6)

- **Observed on 26 December 2026.** A synthetic 100-page result opened in the Linux 5.4.20 editor with 300 PNG images and 99 explicit breaks. A header, body and footer band can occupy a single page. Full-width white gaps are represented by paragraph spacing after accounting for the editor's observed line overhead. Reassembling the stored bands and white intervals recovered every original 96 DPI RGB sample. The 2 pt adjustment per extra paragraph is an empirical workaround. Test other viewer versions and scales before generalizing it.
- **Unresolved.** Extra blue page-break labels appeared over blank regions during scrolling. They do not correspond to additional break nodes in the ZIP. Their occurrence depends on the viewer environment. No Java settings are changed and their absence from physical prints has not been verified.

- Inline PNG, **transparent PNG (real alpha)**, JPEG, **images inside table cells**, AND **full-page lossless PNGs on multi-page documents** all rendered cleanly in v5.4.20 with **0 stderr errors** (`uyap_editable_p1.png`, `uyap_editable_page2.png`, `uyap_visual_p1.png`, `uyap_visual_page2.png`).
- `U+FFFC` occupies 1 UTF-16 code unit in `<content>`.
- Visual mode emits `visual_mode.editability_lost` and `visual_mode.uyap_unverified` on new documents. The Linux lab opened particular 1–100 page fixtures at `-Xmx200m`. Decoded pixel memory, palette, concurrent JVM allocations and page complexity all matter. ZIP size alone cannot predict whether a file will open.

---

## 3. Writer decisions and limits

- **Paper.** The current writer and reader map `mediaSizeName` 1 to A4, 2 to A5, 3 to US Letter, 4 to JIS B5 and 5 to US Legal. The writer fits unsupported sizes, including A3, onto A4 and reports the change. The 5.4.20 status bar showed A4, A5, LETTER, B5 and LEGAL for the respective generated samples and A4 for the fitted A3 sample. This checks editor labels, without measuring printed dimensions or excluding other codes.
- **Mixed orientation.** The editor uses one document-wide `pageFormat`. Editable sections share that layout. Visual pages of other shapes are fitted within it. Check the scale of small text.
- **Links.** For supported web and email targets the writer places `urlLinkData` on text spans. Unsupported targets retain visible text with a warning. A round trip checks the XML and link counts. The 5.4.20 lab showed blue, underlined text for a synthetic HTTPS target. We did not follow it or verify save-back and live navigation.
- **Shading and fonts.** A light foreground that would become illegible when dark cell shading is lost is remapped with a diagnostic. Font substitution and line wrapping can change the number of pages, especially in editable tables. Exact parity across Windows, macOS and Linux remains unverified.
- **Signing.** A physical smart card or mobile signature workflow is outside this lab. Udfora creates unsigned files only.
