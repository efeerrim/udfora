# Üçüncü taraf bildirimleri / Third-party notices

**Yerel inceleme için. Dağıtım onayı verilmedi.** Bu döküm, Cargo.lock içindeki
tüm harici sürümleri kapsar. Hedef dışı platformlar, isteğe bağlı kod çözücüler,
derleme ve test araçları da dahildir. Paketlerin özgün lisansları korunur.
Dağıtmadan önce gerçek ikilide yer alan bileşenleri, gömülü verileri, işletim
sistemi bileşenlerini ve ilgili kaynak kodu teslimini ayrıca inceleyin.

**For local review. Distribution has not been approved.** The inventory covers
every external version in Cargo.lock, including other platforms, optional
codecs, build tools and test packages. Components keep their own terms.
Check the actual binary, embedded assets, platform components and delivery
of Corresponding Source separately before distribution.

## Dosyalar / Files

- `packages.tsv` lists the manifest license, locked archive digest, root notice
  count and declared authors. Authors are not proof of copyright ownership.
- `files.tsv` links each notice to its full text under `texts/`. Identical
  texts share a file. The filename is its SHA-256 digest. The `#bytes=X-Y`
  suffix identifies an inclusive, zero-based range in a locked source file.
  The Rust standard library notice is included as inert text when available.
- `REVIEW.tsv` preserves the raw review triggers. Each item has a checksum-bound
  decision in `LICENSES/third-party/ASSESSMENT.tsv` at the package root. The
  column `package_scope` reports normal and build dependency trees for binaries
  packaged without HEIC. All entries also affect the all-target vendor archive.
  `hold` requires additional evidence before the affected artifact is shared.
  `source` requires preserving the notice and delivering the complete matching
  source. `notice` records the identified grant and accompanying attribution
  for the reviewed artifact. Keep these obligations on every rebuild.
  The table is an engineering decision. See `docs/LICENSING.md` for limits.
  A fallback MIT text does not establish a missing copyright notice.
- In the source tree, `supplements.tsv` records versioned additions and digests.
  `source` is an upstream repository notice, `license` a shared license text,
  `asset` an embedded or supplemental notice and `review` a flagged item. Update these rows
  when the lockfile changes. Preserve any project-specific notices, even when
  two packages declare the same license.
  Run `scripts/third-party-notices.sh OUTPUT_DIR` with a populated Cargo cache
  and a new directory. No dependency or license is downloaded by the script.

## İncelenecek noktalar / Review items

- Preserve the Adobe CMap, PDFium/Foxit font, Druid and Unicode notices.
  Keep Cantarell under OFL 1.1. Verify glyph provenance for Iced-Icons.
  The 12 source files in iced_tiny_skia 0.14.1 match the corresponding
  [Iced tree](https://github.com/iced-rs/iced/tree/38237dd294da3256c2ac4d3f8288fc73956c91e0/tiny_skia).
  Fira Sans is feature-dependent.
- Check the MPL attribution in sctk-adwaita and the LGPL-2.1-or-later KDE
  protocol definitions before shipping a Linux build.
- Confirm the Apple SDK terms, objc2 bindings and missing or non-versioned
  notices for block, dispatch and malloc_buf before shipping a macOS build.
- Where alternatives exist use Apache-2.0 for self_cell and MIT for r-efi. Retain all
  terms joined by AND. HEVC patent rights require a separate assessment.
