# Local rendering and limits

## Selecting a renderer

The CLI and desktop use the same local registry. `udfora --json formats` returns the available modes and `libreoffice.kernel_isolation`. It omits the installation path. A detected executable may still lack the required Writer or Calc filter. Failed imports, missing output and timeouts are reported to the caller. There is no background listener.

| Path | Implementation | Cost and limitations |
| --- | --- | --- |
| PDF, or a full PDF preview in Pages | CPU rendering in Rust using hayro | Works without an office installation. Review complex transparency, forms, annotations and font substitution. |
| PNG, JPEG, TIFF, BMP, WebP | Rust decoders under image, pixel and byte budgets | Each TIFF page becomes a separate page. No OCR. |
| HEIC, HEIF | Optional Rust software decoder for one still HEVC photo | Enforces byte and pixel limits and rejects collections and timed images. The desktop uses the same decoder. Check color fidelity when input precision exceeds 8 bits per channel or an ICC profile is present. |
| DOCX, ODT, RTF, HTML, XLSX, ODS in Visual | Local LibreOffice exports a sanitized working copy to PDF, followed by the same Rust PDF path | Adds a process launch and the host's available fonts and filters. Office pagination can differ from the source application's. |
| DOC and XLS | Local LibreOffice upgrades a prepared copy to DOCX or XLSX for Editable, or exports PDF for Visual | Both modes require a working local renderer. Saved values are preferred to recalculation. |
| Desktop layout | Local page layout and embedded images, or PDF page rendering where available | Useful for comparison. Only the official editor can establish its own pagination. |

The desktop's Settings panel and `udfora --json formats` use the same discovery code. A standard installation needs no PATH edits. Install Writer and Calc separately if desired. Udfora never installs or fetches a component. An application can be detected yet fail to export a particular document.

| Operating system | Locations checked before PATH |
| --- | --- |
| Windows | Program Files directories, per-user LocalAppData and its Programs directory, `LibreOffice\program\soffice.com` or `.exe` |
| macOS | System and user Applications, Homebrew and `/usr/local/bin` |
| Linux | System binary and LibreOffice program directories, versioned `/opt/libreoffice*`, Snap, then the system or user Flatpak |

An administrator or test may explicitly set `UDFORA_SOFFICE_PATH` to a trusted absolute local executable. An invalid override disables discovery instead of silently choosing another installation. Relative PATH components and syntactically obvious network paths are excluded. Drive letters, mounts and symlinks can still refer to remote locations. Use a trusted local installation and local input and output folders.

## What happens to a document

1. The engine classifies the bytes, bounds input and prepares a working copy. For XML office formats it reads bounded packages and reconstructs allowed parts. It neutralizes binary fields and external links on copies of legacy files. HTML and RTF have separate sanitizers. External images are never fetched. Removing content without an embedded replacement generates a fidelity error.
2. Each invocation gets its own staging directory, output directory, temporary home and LibreOffice profile. On Unix we request mode 0700 for the staging tree and 0600 for the working copy and profile files Udfora creates. These modes are applied at creation through [tempfile permissions](https://docs.rs/tempfile/3.27.0/tempfile/struct.Builder.html#method.permissions) and Unix open options. The profile disables macro execution, active content, external link updates and update checks. No personal LibreOffice configuration is reused.
3. On Linux, where available, bubblewrap isolates network, user files and the process tree. Flatpak uses restricted permissions including network removal. When neither is available, a restricted profile and blocked proxy settings provide weaker protection. This fallback **cannot guarantee OS-enforced network isolation**. For sensitive documents use a machine with verified isolation or choose an available built-in path.
4. The default timeout is 90 seconds, capped at 600. Staging is checked periodically against 1 GiB and 20,000 files. Unix applies a 512 MiB single-file limit and a 4 GiB address-space limit where supported. These limits are distinct from peak RSS and do not provide a universal job-wide memory cap. Cancellation and timeout trigger process-tree cleanup. The returned document is read under the normal size limit before the temporary directory is dropped.
5. Termination outside the cancellation path can leave a private directory behind. A later render checks for an owned directory with the Udfora staging marker older than one hour. The prefix alone never authorizes removal. Windows uses the per-user temporary directory and its inherited permissions.
6. The same validation and atomic output policy applies to native and LibreOffice routes. A preview or a successful process exit does not authorize an output by itself.

Unix launches a dedicated process group. On Windows, [Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) apply a 4 GiB per-process memory limit to assigned processes and terminate remaining members on handle close. The helper assigns the job just after spawn. A descendant started before assignment could escape. Failure to attach stops the job, without an unrestricted retry. A timeout test passed on a Windows binary under Wine. Native Windows Office export and cleanup still need an on-device check.

The blocked-proxy fallback on Windows, macOS and some Linux installations does not provide a kernel network boundary. Environment filtering, sanitization and macro policy remain in effect. For confidential records requiring a guaranteed disconnected host, check the containment status and use a managed offline workstation. Neither the system Java settings nor the user's LibreOffice profile are edited. A local preview can use the same external renderer.

## Distribution decision

The default build uses a separately installed LibreOffice. This avoids shipping a full office suite and making Udfora responsible for binary security updates, platform-specific filters, font licensing and redistribution notices. A bundled option would need a per-platform inventory of licenses, corresponding source availability where applicable, update policy and installer testing. No office binary, font collection, PDFium binary or UYAP Editor is distributed here.

The built-in Rust layout handles document previews and direct editing. It cannot reproduce Word's or Calc's complete pagination rules. Another PDF renderer could address specific PDF gaps, but would still need an office layout engine. See [dependencies](DEPENDENCIES.md) for the licensing and packaging comparison.

## Reproducing the checks

Install LibreOffice Writer and Calc separately and run the workspace tests with `UDFORA_REQUIRE_LIBREOFFICE=1`. The integration tests exercise synthetic macros, a local link sentinel, saved spreadsheet values, cleanup after interruption and an isolated user profile. The [Phase 03 report](PHASE-03.md) identifies which backend was actually tested. A passing sentinel test only covers the tested fixtures and configuration.

## Audit controls for local printing

On Unix the renderer points CUPS at a nonexistent socket inside the working directory. This prevents a local printer lookup observed on loopback during an XLS conversion. The Linux tests inspect IP activity, the process tree and staging files separately. The renderer can still use local Unix sockets. An isolated profile alone cannot establish network isolation on other operating systems.

The hardened profile can omit an Office Math object. The DOCX preparation step converts a supported literal run sequence to escaped, passive text in the disposable copy. The 12.5 pt size is calibrated to the first line of two specific Writer documents. Structured math such as a fraction is refused when it cannot be reproduced safely. Active content stays disabled.

Word inline images are compared to the printable area of their own section. When an oversized frame is found, the engine also checks the transformed image corners in the exported PDF against the page and active rectangular clipping bounds. It allows 0.5 pt for coordinate rounding. A confirmed crop blocks ordinary Visual and Auto output. A missing image in this check is a refusal if no image can be verified. Explicit Editable remains available when it passes its separate checks. This guard can be conservative for deliberately cropped pictures and does not establish a one-to-one mapping of all Office images, vector shapes or floating objects. It never stretches a frame, uncrops hidden pixels or rewrites a source. The print check does not change a user-supplied PDF's intentional clipping.

Calc can remove the end of a label before constructing the PDF. For XLSX, XLS and ODS we compare counts of words and plain numeric tokens in source table paragraphs with those painted in the printout. Decimal punctuation is normalized without rounding. An unexpected sequence of hash marks or a missing printed value stops conversion. For a printable XLSX formula without a cached value, a second isolated export must supply a result for the corresponding cell. It must also appear in the printed text. An ODS formula without a saved value needs recalculation and saving in the original application. Review placeholders are excluded. We also flag glyph centers outside the clip or page. A failed check blocks ordinary saving. This detector cannot establish correct placement of every cell, localized number formats, the independent mathematical correctness of formulas or complete print ranges. Different text shaping or formatting may trigger a conservative refusal. See the [audit](PHASE-03-AUDIT.md) for positive and negative controls.

### Missing glyphs

A synthetic two-page DOCX contained U+1F4CB. On Apple Silicon the isolated Writer export mapped a painted byte `00` to that character in `ToUnicode`. In its embedded Liberation Sans subset the character map had no drawing for code zero. Both an independent PDF renderer and the UDF image showed the missing-character box. Extraction recovered the original character. On Linux the same file used a Type 3 font and the clipboard was visible. See the [OpenType character map](https://learn.microsoft.com/en-us/typography/opentype/spec/cmap) for the meaning of glyph index zero.

The [regression](../tests/regression/print_glyph.rs) exercises the actual page operators. For local LibreOffice exports, a visible zero code in a single-byte TrueType subset starting at zero with a Unicode map and no explicit encoding is unverified. Conversion stops even with `--allow-degraded`. Unused entries, zero bytes in multibyte codes and original PDFs have different semantics. This is a conservative check for a specific export pattern. It cannot certify every glyph, font substitution or line break. Visually inspect any PDF used as an alternative.
