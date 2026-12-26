# AGENTS.md — Udfora Engineering Guide

This repository builds **Udfora**, an open-source (GPL-3.0-or-later), local-first Rust + Iced desktop application and CLI that converts documents into Türkiye's UYAP `.udf` format.

## Read First (Context Pointers)

- Modifying UDF XML serialization, UTF-16 offsets, tables, or validation: read [`docs/UDF-SPECIFICATION.md`](docs/UDF-SPECIFICATION.md) first.
- Changing workspace crates or conversion stages: read [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).
- Adding or replacing dependencies: check [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md) and [`deny.toml`](deny.toml).
- Editing desktop UI in `crates/udfora-desktop`: read [`docs/DESIGN.md`](docs/DESIGN.md).
- Editing OS context menus or file openers: read [`docs/PLATFORM-INTEGRATION.md`](docs/PLATFORM-INTEGRATION.md).

## Non-Negotiable Boundaries

1. **Rust-first + Iced native UI**: Never introduce Electron, WebView, Tauri, Node runtime, or cloud APIs.
2. **Offline & private**: Zero telemetry, zero analytics, zero runtime network fetches. Never fetch external images, fonts, templates, or DTDs referenced by input documents.
3. **Never touch original documents**: Always write outputs via `udfora_core::write_atomic` with `OverwritePolicy::Forbid` by default.
4. **No background daemon**: OS context menus invoke `udfora` on demand and terminate immediately.
5. **Distribution rights**. Apply GPL-3.0-or-later to Udfora. Retain prior Apache and third-party notices. Review the exact version, linking, corresponding source, font, patent and codec obligations before shipping. Follow [the licensing record](docs/LICENSING.md) and [local distribution checks](docs/DISTRIBUTION.md). Do not add a blanket GPL or AGPL allow rule.
6. **Engine isolation**: `udfora-core`, `udfora-document`, `udfora-udf`, `udfora-render`, `udfora-validate`, and `udfora-convert` must never depend on `iced`, `rfd`, `open`, or OS file-manager APIs. `udfora-cli` and `udfora-desktop` share the exact same engine entrypoints.

## Rules for Modifying the Conversion Engine

- **Preserve source fidelity**: Never silently discard an input element. Represent unmappable elements as `UnsupportedElement` and emit a bilingual (`en` + `tr`) `Diagnostic`.
- **Never switch modes silently**: `ConversionMode::Editable` on a scanned PDF must fail with `ConvertError::EditableModeRequiresTextLayer`; never silently fall back to image-based `VisualPreservation`.
- **Maintain UTF-16 offset accuracy**: UDF `startOffset` and `length` count UTF-16 code units (Java `String` indexing). Any change to `udfora-udf::writer` must pass `udfora-udf::utf16` property tests and `udfora-validate` round-trip checks.
- **Never copy signatures**: Never copy `sign.sgn` or `uyapdogrulamakodu` from a signed source UDF into generated output.
- **Separate validation dimensions**: Keep structural validity, model fidelity, and visual verification distinct. Report visual verification as `Unavailable` whenever official UYAP rendering is not present.
- **Regression test every bug**: Any discovered conversion defect requires a synthetic regression test in `tests/regression/` before the fix is considered complete.

## Security Requirements

Treat every input document as hostile:

- Always read ZIP archives through `udfora_core::SafeZipArchive` (enforces compressed size, decompressed cap, compression-ratio ZIP-bomb guard, entry count, duplicate rejection, encryption rejection, and path traversal rejection).
- Always parse XML with `roxmltree::ParsingOptions { allow_dtd: false, .. }` and explicit depth/node bounds (XXE immunity).
- Never execute macros (`word/vbaProject.bin` is ignored with a `security.macros_ignored` diagnostic).
- Never log raw document text or unredacted sensitive file paths (`udfora_core::redact_path_for_log`).
- Never commit real patient records, real court filings, credentials, or PII into `tests/`. Use synthetic fixtures only.

## Test levels

- **FAST** during development. Run `scripts/check.sh fast udfora-render` or substitute the edited crate. This checks workspace formatting, checks compilation and Clippy on that crate and runs its unit tests. Include the relevant regression selector, for example `scripts/check.sh fast udfora-convert --test phase03_engine_regressions docx04::`. Keep historical cases and strengthen their assertions when an intentional default changes.
- **FULL** before a PR, merge or major milestone. Run `scripts/check.sh full` with ShellCheck, actionlint, cargo-deny and a current RustSec database. On the Office test host set `UDFORA_REQUIRE_LIBREOFFICE=1`. Run the full suite, headless and desktop builds, license and advisory review, and both codec feature paths. Record unavailable native targets separately. A failed gate blocks release packaging.
- **EXTENDED** only after major engine changes or for a release candidate. Run `scripts/check.sh extended CASES.tsv NEW_DIRECTORY` on selected synthetic documents. Each tab-separated row contains a unique case name, mode, source path and sample view count. Zero requests conversion and measurement only. A positive count requires the isolated Linux UYAP lab (`UYAP_HOME`, Java, Xvfb, bubblewrap, xdotool and scrot). Check positions, actual page count, numeric values and images independently. A captured view need not equal a page. Reuse earlier checks by input and output digest where the build can produce an identical document. Keep the 2.2 GiB audit archive private and in place.

Run only the relevant heavy cases. Ordinary UI and metadata changes do not require new editor galleries. Do not copy previous lab archives into new folders. Treat the expected counts in historical reports as a baseline, never as a pass criterion.

## Individual build and test commands

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p udfora-cli -- --version
# Headless / software rendering fallback check for desktop:
ICED_BACKEND=tiny-skia cargo build -p udfora-desktop
```

## Coding Standards

- Workspace forbids `unsafe` (`unsafe_code = "forbid"`) and `dbg!` (`clippy::dbg_macro = "deny"`).
- All user-visible strings and diagnostics must provide both Turkish (`tr`) and English (`en`) variants.
- Do not suppress compiler warnings, clippy lints, or failing tests to achieve a green build.
- Do not exaggerate verified compatibility: official UYAP Editor compatibility remains **unverified** until tested directly inside the official UYAP Document Editor GUI.

## Fidelity guardrails and remaining limits

- Read [the independent audit](docs/PHASE-03-AUDIT.md), [the original Phase 03 results](docs/PHASE-03.md) and [renderer notes](docs/LOCAL-RENDERING.md). Use `udfora formats` for current mode availability. Keep the shared registry, parser dispatch, CLI and desktop in sync.
- `convert_bytes_with_hint` permits inspection of rejected candidates. Always check `ensure_writable` before persistence. Require a completed comparison. Only explicit fidelity review can waive a fidelity error. Auto must not write a degraded copy or a preview whose completeness is unknown. Preserve structure and security flags even when diagnostics are capped.
- Check source content separately from UDF round trips. Reproduce page, amount, border and glyph defects with positive and negative controls. Check the original content, PDF printout and the official editor separately.
- Keep the 80 MiB adaptive RGB target, 96 MiB image estimate threshold and exact-DPI behavior covered by regression tests. Verify changes in the official GUI with synthetic fixtures and the default 200 MiB Java heap. A local preview or an existing lab result cannot certify a new document.
- V5.4.20 workarounds include cell indents, open-edged continuation cells for vertical merges, fallback for double borders, contrast adjustments for ignored shading and explicit supplementary character transcription. A document has a single page layout.
- The opt-in `heic` feature accepts one still HEVC photo. Keep it off by default and in all beta artifacts. Keep multi-photo collections and sequences fail-closed. Test `--all-features` and `--no-default-features` and review [codec distribution notes](docs/DEPENDENCIES.md) before packaging.
- For a large visual file, compare the 96 DPI trial with the full RGB reference. Preserve every color and reject splits through ink. Verify the actual chosen DPI, physical placement and final UDF digest. See [Phase 04](docs/PHASE-04.md).
- A DOCX photo can fit the declared margins while the local printout crops it at the footer. Preserve the actual PDF clip check before accepting Auto or visual Word output. Cover both the fitting and clipped controls in `tests/regression/print.rs`. Intentional cropping in a direct PDF input has separate semantics.
- Leave live XDG directories in place when removing menu files. They can belong to a running file manager. Verify that only Udfora registrations disappear, then reinstall without restarting the manager. Explicit export trees can be pruned.
- [Phase 05](docs/PHASE-05.md) records Apple Silicon execution and temporary Automator tests. Finder menu visibility, Intel execution, Windows hardware, native Linux ARM64, physical printing and signatures still need direct tests. Windows builds use classic verbs. Preserve native keyboard access where Wayland file drop and screen-reader support are incomplete.
- The public beta includes unsigned Linux and Windows packages. Keep staging directories private. Do not distribute macOS binaries or the all-platform source archive while the Apple review is open. Review every row of [the assessment](LICENSES/third-party/ASSESSMENT.tsv), keep actual runtime resources and notices in sync, and run `scripts/verify-dist.sh DIRECTORY --check-holds` before considering distribution. Check the [test tiers](docs/TESTING.md) and [license checklist](docs/LICENSING.md). Preserve any earlier device build with its matching source. Store evidence under the ignored `.local-fixtures/` directory. Never upload local artifacts or sign without explicit authorization.
- For v0.1.0-beta.1, keep one frozen first-party manifest for every platform. Generate Linux and Windows Corresponding Source with `scripts/source-package.sh --linux-windows DIRECTORY`. The corresponding gate is `scripts/verify-dist.sh --linux-windows DIRECTORY --check-holds`. It must exclude Mac binaries, full vendoring and all held crates. Changes to `Cargo.lock`, the cold resolver list or registry digest require review of the affected targets. Keep the full-set gate intact. Read [release notes](docs/RELEASE-NOTES.md) before relying on historical device evidence.
