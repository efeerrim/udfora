# Third-party notices

Keep this file with [NOTICE](NOTICE), [LICENSE](LICENSE) and [LICENSES](LICENSES). The workspace license covers Udfora's own work. It does not replace any terms below.

- The Turkish annotation table in `crates/udfora-udf/src/emoji_tr.rs` derives from Unicode CLDR. Retain the [Unicode copyright and permission notice](LICENSES/Unicode-3.0.txt).
- The dependency inventory comes from the actual [lockfile](Cargo.lock) and Cargo metadata. Run `scripts/third-party-notices.sh NEW_DIRECTORY` after populating the locked Cargo cache. Include the resulting notices directory alongside this summary. The inventory includes multiple targets, development tools and optional components, so an entry does not imply that a specific executable includes that package.
- Inspect bundled resources separately. Hayro includes Foxit fonts and Adobe mappings. Iced and its windowing stack include icons, code with additional notices, font resources and Wayland protocol definitions. Preserve the upstream terms and any required source. Check the exact compiled features and [distribution record](docs/LICENSING.md) before sharing binaries.
- The [fixture record](tests/fixtures/README.md) covers synthetic test assets. Tools used to create reference images and sample inputs stay outside the package. The private audit archives are excluded.
- UYAP Document Editor, Java, LibreOffice, vendor smart-card software, platform SDKs and system fonts are separate software. No permission to redistribute them is asserted. Do not include them in an Udfora package.

See [component decisions](docs/DEPENDENCIES.md) for codec and renderer choices. A metadata scan alone cannot establish redistribution rights for a product.

## Embedded desktop resources

The application icon in `packaging/assets` is an original Udfora design. Iced embeds a separate seven-glyph font. Preserve these notices together with the font.

- [Iced-Icons](LICENSES/third-party/texts/Iced-Icons.txt) carries a Fontello notice. The triangle, check mark and four directional glyphs match shapes from [Font Awesome 4](https://fontawesome.com/v4/license/) by [Dave Gandy](LICENSES/third-party/texts/Font-Awesome.txt). Retain the [SIL Open Font License 1.1](LICENSES/third-party/texts/OFL-1.1.txt) for the font material. Do not sell the font separately.
- U+E801 represents the [Iced mark](https://github.com/iced-rs/iced/blob/3997291f318a8bc06fa522f5579836fb3feb94df/widget/assets/iced-logo.svg). Keep the [Iced copyright and MIT permission](LICENSES/third-party/texts/iced.txt). No endorsement or trademark rights are claimed. Udfora uses its own icon for identification.
- The [distribution notice](LICENSES/third-party/texts/Iced-Icons-OFL.txt) applies OFL 1.1 to this exact combined font. Iced's MIT permission covers the added glyph, including sublicensing. Keep both grants, the original credits and the font's name. See the [OFL FAQ](https://openfontlicense.org/ofl-faq/) and [scope of the review](docs/LICENSING.md#pinned-distribution-review).
- The iced_graphics source package also contains Fira Sans Regular. Keep its [copyright and trademark notice](LICENSES/third-party/texts/FiraSans-Regular.txt) and OFL 1.1. Preserve the license for Cantarell in sctk-adwaita and the bundled test fonts' own licenses.

## Linux desktop source and permissions

Part of the header curve in [sctk-adwaita 0.10.1](https://github.com/PolyMeilex/sctk-adwaita/blob/d5f343c45c04d4a026db57f76760819b7325db00/src/lib.rs#L712-L771) derives from [snui](https://gitlab.com/snakedye/snui/-/blob/4337565c788c973e7f7a63ced068f5c91a6e68de/src/widgets/shapes/rectangle.rs#L53-92) by Bryan Ndjeutcha. Retain the crate's MIT notice and the [MPL-2.0 terms](LICENSES/third-party/texts/MPL-2.0.txt). Treat the containing file as MPL-covered. Its complete source is in `vendor/sctk-adwaita-0.10.1/src/lib.rs` in the matching source archive. Where [MPL §3.3](https://www.mozilla.org/en-US/MPL/2.0/#distribution-of-a-larger-work) applies to the combined work, recipients may also use that eligible covered source under GPL-3.0-or-later. Keep the original MPL option and notices.

The Linux desktop uses bindings generated from KDE's blur protocol via winit. The protocol is copyright 2015 Martin Gräßlin and 2015 Marco Martin, LGPL-2.1-or-later. The full LGPL 2.1 text is in `LICENSES/third-party/texts/LGPL-2.1.txt`. Retain the XML notices alongside the Rust wrappers' licenses. Source includes `vendor/wayland-protocols-plasma-0.3.12/plasma-wayland-protocols/`, the Wayland scanner, and the calling application. Recipients may modify the library and application, rebuild and relink them, and reverse engineer the combination for debugging modifications.

For either component, obtain `udfora-<version>-linux-windows-source.tar.gz` alongside the matching binary with no extra charge. Distributors must supply the actual archive and [build instructions](docs/LICENSING.md) to recipients. This private build has no public download site.

## Apple bindings and legacy notices

The macOS build uses objc2 and related crates. Retain the [historical MIT notice](LICENSES/third-party/texts/objc2-mit.txt) naming Steven Sheldon, the [SDK note](LICENSES/third-party/texts/objc2-apple-sdk.txt) and the [later upstream notices](https://github.com/madsmtm/objc2/commit/ee9a7ada2131f5944b8750428e265c15632f2a19) naming Mads Marquart. The latter are included as [MIT](LICENSES/third-party/texts/objc2-2026-MIT.txt), [Zlib](LICENSES/third-party/texts/objc2-2026-ZLIB.txt) and [Apache-2.0](LICENSES/third-party/texts/objc2-2026-APACHE.txt). Use only options offered by each locked manifest. The additional texts do not change a release's terms. The maintainer [confirmed the manifest licenses](https://github.com/madsmtm/objc2/issues/826#issuecomment-6103078978) and [left contributor coverage open](https://github.com/madsmtm/objc2/issues/826#issuecomment-6107377999).

- For block 0.1.6, dispatch 0.2.0 and malloc_buf 0.0.6 include the [release credits](LICENSES/third-party/texts/Legacy-MIT.txt), [MIT terms](LICENSES/third-party/texts/MIT.txt) and original manifests. Preserve the [2020 malloc_buf notice](LICENSES/third-party/texts/malloc_buf.txt) with its [later source revision](https://github.com/SSheldon/malloc_buf/commit/d9a3e539642bd90e07df458d226b19cdfa606863). The old releases contain no separate copyright lines.
- objc2 0.6.5 cites [Rust PR 138944](https://github.com/rust-lang/rust/pull/138944) in its OS version helper. Keep [The Rust Project Contributors' permission](LICENSES/third-party/texts/Rust-PR138944-MIT.txt) and [copyright details](LICENSES/third-party/texts/Rust-PR138944-COPYRIGHT.txt).
- Keep the [SDK source restrictions](docs/LICENSING.md#pinned-distribution-review) separate from the Rust grants. The installer does not include Xcode, macOS frameworks or an Apple SDK.
