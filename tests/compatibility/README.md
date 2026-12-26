# Official UYAP Document Editor Compatibility Matrix

## Phase 04 verification

Use [the current results and limits](../../docs/PHASE-04.md) together with the [independent baseline](../../docs/PHASE-03-AUDIT.md). Follow the [test policy](../../docs/TESTING.md) to reuse verified source and UDF digests. Use only non-sensitive fixtures. Install the official Linux editor separately. The capture helper requires Java, Xvfb, xauth, xdotool, scrot and working bubblewrap namespaces. Keep output local.

```sh
cargo build --release --locked -p udfora-cli
mkdir -p .local-fixtures
target/release/udfora convert synthetic.pdf --mode visual --output .local-fixtures/test.udf
target/release/udfora validate .local-fixtures/test.udf --json
UYAP_HOME=/path/to/UYAPEditor JAVA=/path/to/java \
  scripts/uyap-capture.sh .local-fixtures/test.udf .local-fixtures/capture 10
```

The last argument is the number of viewports to capture. Each run needs a fresh directory. The helper uses a temporary editor home under it, a 200 MiB Java heap and a 1280 × 1600 X display. It records window-title latency, screenshots and unfiltered editor stderr. Verify the page count in the status bar and inspect the first and last visible rows of each page. Scrolling can span pages or repeat the last viewport. Repeat incomplete captures. The helper only records evidence and detects some launch and rendering errors. A zero exit code alone is insufficient to establish fidelity.

## Phase 02 archive

> **Phase 02 Verification Environment**: Live GUI testing performed on **2026-12-25** using official **UYAP Document Editor v5.4.20** (`uyapeditor_5.4.20_amd64.deb`, SHA-256 `5a31393af180723c8dff1e88e58c34ba5a5f85e43c197d0e05048de3b96a059f`, OpenJDK 1.8.0_242) running inside an isolated `xvfb-run` sandbox (`/tmp/udfora-uyap-sandbox`). Official editor binaries are **never** bundled or distributed with Udfora.

| Fixture / Feature | Official UYAP Editor v5.4.20 Status | Evidence / Notes |
| --- | --- | --- |
| Turkish diacritics (`çğıİöşüÇĞÖŞÜ`) & heading styling | **Verified (Pass)** | `uyap_editable_p1.png`, 0 stderr bytes |
| Non-BMP emoji sanitization (`📋` → `?`) | **Verified (Pass)** | Raw surrogate crashes JDOM; sanitized output opens cleanly (fail-closed warns user) |
| Full 4-side `TableGrid` borders (`borderSpec="31"`) | **Verified (Pass)** | `uyap_editable_p1.png` (fixes Phase 01 `borderSpec="15"` missing left border) |
| Integer `columnSpans` (no float NPE) | **Verified (Pass)** | Phase 01 floats crashed with NPE; Phase 02 renders with 0 stderr bytes |
| Horizontal merge (`colspan="3"`) | **Verified (Pass)** | `uyap_editable_p1.png` |
| Vertical merge (`rowspan="2"` → nested 1-col subtable) | **Verified (Pass w/ width note)** | Zero cell shifting (`uyap_editable_p1.png`); outer vs nested widths may scale independently |
| Cell padding (paragraph indent/spacing emulation) | **Verified (Pass)** | No text touches borders in `uyap_editable_p1.png` |
| Asymmetric cell border (`borderSpec="11"` next to `"31"`) | **Verified w/ format limit** | Neighbor cell draws shared seam edge (UYAP cell-owned border model) |
| Transparent PNG inside table cell | **Verified (Pass)** | Alpha transparency rendered cleanly in `uyap_editable_p1.png` |
| Explicit page break (`<page-break><paragraph>...`) | **Verified (Pass)** | Native dashed blue `Sayfa Sonu` line (`uyap_editable_p1.png`) |
| Embedded chart PNG on Page 2 | **Verified (Pass)** | Crisp aspect ratio, zero clipping (`uyap_editable_page2.png`) |
| Footer `PAGE` number (`pageNumber-spec="BSP32_40"`) | **XML Verified** | Matches official `official_pagenum_only.udf`; print/export verification queued for Phase 03 |
| DOCX Visual Preservation (LibreOffice → `hayro` PNG → UDF) | **Smoke-verified (2 pages)** | `uyap_visual_p1.png`, `uyap_visual_page2.png`, 0 stderr bytes; warns `visual_mode.uyap_unverified` for large scans until multi-dozen-page heap limits are tested |
| Double border (`borderStyle-double`) | **Mapped to `plain`** | Unsupported in v5.4.20; emits `udf.double_border_mapped_to_plain` |
| Cell background shading (`fillColor`/`background`) | **Not rendered in v5.4.20** | Emits `udf.cell_shading_unverified` |
| Mixed portrait/landscape sections | **Unsupported in UDF 1.8** | Global `<pageFormat>`; emits `udf.mixed_section_layout_unsupported` |
| Native clickable hyperlinks | **Unverified XML** | Flattened to text with `udf.hyperlink_flattened` |
| Qualified e-signature (`sign.sgn`) | **Not executed** | Requires physical smart-card/mobile token; source signatures are never copied |
