# Licensing and distribution

Udfora's own source code and designs use **GPL-3.0-or-later**. See [LICENSE](../LICENSE) and [NOTICE](../NOTICE). This is an engineering record for maintainers. The [beta downloads](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.1) cover Linux and Windows. The [matching source](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-windows-source.tar.gz) contains the project and the reviewed offline registry. macOS packages and the full vendor archive remain excluded.

## Authority and scope

On 26 December 2026 the project owner expressly confirmed the right to license all original Udfora code and designs under GPL version 3 or later. This declaration is the basis for the change. The starting Git history contained an empty initial commit and could not establish authorship by itself. Separate code, data, fonts, tools and sample documents retain their authors' rights.

Copies already granted under Apache-2.0 stay under those terms. The [previous license](../LICENSES/Apache-2.0.txt) is preserved. Keep applicable attributions and modification notices for any reused material. The [Apache Software Foundation](https://www.apache.org/licenses/GPL-compatibility.html) describes incorporating Apache-2.0 material in a GPLv3 work. This does not convey permission to replace a third party's license. See [Apache §4](https://www.apache.org/licenses/LICENSE-2.0#redistribution).

The nine crates inherit a single SPDX expression from the workspace. The GPL text applies to the program. Converting a private document does not impose the program's license on its content. No documents, screenshots or logs are part of the corresponding source.

## Binary checklist

1. Freeze the exact revision and changes, Cargo.lock, target, toolchain, selected features, runtime resources and package recipe. Preserve attribution, legal notices, the no-warranty statement and dates of modifications. Include [third-party notices](../THIRD-PARTY-NOTICES.md) and each required license in the package. Verify embedded resources and dynamically loaded libraries against the finished binary.
2. Prepare a matching, rebuildable source distribution, including the preferred form of changes, generators, scripts controlling compilation and installation, interface definitions and the required non-system dependencies. Test the build offline. A lockfile alone does not supply that source. Review exceptions for ordinary tools and system libraries against the real build. Exclude local evidence, signing material, private configurations, actual documents and proprietary SDKs.
3. For downloads, make the matching source available with equivalent access at no extra charge from the same place. Keep it available for as long as required. For physical distribution, accompany the binary with its source on a durable medium or meet another applicable §6 option. Supply installation information if the User Product conditions apply. Do not rely on an inaccessible private repository or promise later delivery without meeting the relevant conditions.
4. Recipients must retain their rights to use, modify and redistribute the covered work. Check additional platform, signing, installer, patent and store terms. Do not distribute when obligations conflict. Retain the actual notices and corresponding source of MPL/LGPL components as applicable. A GPL-2.0-only component without an exception has no common GPL version with Udfora. For AGPLv3 combinations analyze §13, including the network-interaction requirement for the combination, before adopting one.

See the [GPL text, §§0–7 and 10–14](https://spdx.org/licenses/GPL-3.0-or-later.html), [Mozilla's MPL guidance](https://www.mozilla.org/en-US/MPL/2.0/FAQ/) and [component review](DEPENDENCIES.md). Running or modifying a private copy alone does not require public posting of source. Distribution to recipients, even a limited group, needs separate review.

## Why GPL-3.0-or-later remains

| License for Udfora | Conditions relevant to this decision |
| --- | --- |
| [GPL version 3 or later](https://opensource.org/license/gpl-3-0) | Matches the owner's intent for distributed derivatives. Use §§1 and 6 for Corresponding Source and §11 for contributor patents. Our packaging scripts can supply rebuildable source. |
| [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) | Permissive, with contributor patent terms and termination under §3. Section 4 covers license, changed-file and applicable NOTICE requirements. Simpler for proprietary reuse, but loses the preferred reciprocal terms. |
| [MIT](https://opensource.org/license/mit) | Short notice and permission conditions. No express patent grant. It would also give up reciprocity. |

Changing the application's license would leave third-party copyrights, Apple SDK restrictions, MPL/LGPL obligations and the HEVC question in place. Neither alternative resolves a specific outstanding item. Do not use any of these choices to relicense another author's contribution.

## Pinned distribution review

The [decision table](../LICENSES/third-party/ASSESSMENT.tsv) retains all 25 raw flags in 22 package versions, keyed by file and archive SHA-256. The review of the remaining 23 flags produced ten notice obligations and thirteen source holds. The other two flags already require source. A notice disposition records what is shipped and the basis used for this version. No legal assurance is implied.

### Author credits and MIT terms

- [block 0.1.6](https://github.com/SSheldon/rust-block/tree/47178790cfc9d4a8b092051d8b413b78bd31254a), [dispatch 0.2.0](https://github.com/SSheldon/rust-dispatch/tree/82d6c7a5b75dc0c71c3f46f87bb6c16a476f7748) and [malloc_buf 0.0.6](https://github.com/SSheldon/malloc_buf/tree/230861bf873ec72a644ae5a1b39fdf0b3a1ce654) each triggered a manifest and a text check. Their published manifests specify MIT and name Steven Sheldon. The corresponding release trees contain no separate copyright line. We retain all supplied notices, the [author attribution with exact revisions](../LICENSES/third-party/texts/Legacy-MIT.txt) and full MIT terms. [Cargo](https://doc.rust-lang.org/cargo/reference/manifest.html#the-license-and-license-file-fields) documents the SPDX declaration. We rely on that grant without inventing a holder or date.
- [Block PR 14](https://github.com/SSheldon/rust-block/pull/14), [dispatch issue 18](https://github.com/SSheldon/rust-dispatch/issues/18) and the [later malloc_buf license](https://github.com/SSheldon/malloc_buf/commit/d9a3e539642bd90e07df458d226b19cdfa606863) do not supply a separate historical notice. Preserve any later clarification. This treatment addresses available attribution. The historical chain of ownership is unconfirmed.
- **block2 0.6.2, objc2 0.6.5 and objc2-encode 4.1.0** are MIT. The first two mark header translation skipped in `translation-config.toml`. The third supplies handwritten type encoding utilities. None has a generated framework tree. Keep the upstream SDK note, earlier Steven Sheldon and later Mads Marquart notices, plus the [Rust helper credit](../THIRD-PARTY-NOTICES.md#apple-bindings-and-legacy-notices). The maintainer [confirmed the earlier manifest terms](https://github.com/madsmtm/objc2/issues/826#issuecomment-6103078978) and [could not confirm every contributor's coverage](https://github.com/madsmtm/objc2/issues/826#issuecomment-6107377999). We preserve those qualifications in the macOS review.

### SDK-derived files

[Apple's Xcode agreement](https://www.apple.com/legal/sla/docs/xcode.pdf), especially §§2.1, 2.4–2.7, distinguishes compliant Mac applications from copying or deriving SDK material. The [binding project's own note](../LICENSES/third-party/texts/objc2-apple-sdk.txt) identifies an unresolved source question. Linking an installed system framework does not convey a right to redistribute headers or copied documentation. GPL §1 excludes qualifying System Libraries. This analysis does not extend that exception to the compiled Rust crates.

| What is included | Decision for this lockfile |
| --- | --- |
| Seven active generated sets on both Mac architectures | dispatch2 plus objc2 AppKit, CoreFoundation, CoreGraphics, Foundation, QuartzCore and UniformTypeIdentifiers. Hold the DMG with its corresponding source pending a documented basis for redistributing the generated material. Include older AppKit and Foundation 0.2.2 in that decision. |
| Six additional generated sets in the full vendor archive | CloudKit, CoreData, CoreImage, CoreText, CoreVideo and IOSurface. Hold the all-target bundle including other inactive generations. |
| First-party Git tree | Includes dependency references, fixture provenance and attribution. Contains no vendored binding sources or SDK. No Apple-source hold identified for these project files. |
| Linux and Windows with their scoped source | No held crate archives. Inactive crates have public Cargo index records solely to resolve the original lockfile. A full vendor tarball would reintroduce the hold. |

The MIT-only generated release is objc2-foundation 0.3.2. For the other twelve flagged releases, retain the available Zlib terms and all applicable credits. Those Rust licensing choices cover the authors' grants. Review actual SDK-derived content, the applicable agreement, earlier contributors and any open-source exceptions before sharing Mac artifacts. No direct GPL conflict was identified in the declared Rust licenses.

### Desktop fonts

The 5,700-byte `Iced-Icons.ttf` has SHA-256 `2289860dbd2201295bf451deb155561abf4b1fb06899d6f1f81eb294bfebb7ec`. The Fontello credit is embedded. The triangle, check and four arrows match [Font Awesome via Fontello](https://github.com/fontello/awesome-uni.font/blob/29d4e3ff028fc850a21b5eaafde0a83f22f59cf1/config.yml). The seventh outline corresponds to the [added Iced logo](https://github.com/iced-rs/iced/commit/1305d3c00fabdf04af179d16135e4b5b1ff22740). The [generator's license guidance](https://github.com/fontello/fontello/wiki/What-about-license%3F) points to the underlying glyph licenses.

The [OFL 1.1](https://openfontlicense.org/open-font-license-official-text/) permits bundling with other software and requires the modified font to remain under the OFL. The distinct family name is Iced-Icons. The [Iced MIT grant](https://github.com/iced-rs/iced/blob/3997291f318a8bc06fa522f5579836fb3feb94df/LICENSE) permits sublicensing its addition. Supply the combined font under OFL with [all credits and permissions](../THIRD-PARTY-NOTICES.md#embedded-desktop-resources). Preserve the original binary, avoid claims of endorsement, and reopen review if the bytes or provenance change. This is a downstream licensing assessment based on the identified inputs. There is no separate upstream certificate for the combined asset.

## Preparing the source locally

Use the [distribution recipe](DISTRIBUTION.md) and keep complete sources, build scripts and notices. On Linux, supply the MPL-covered curve in sctk-adwaita and LGPL protocol inputs in wayland-protocols-plasma with relinking rights. See [Mozilla's guidance](https://www.mozilla.org/en-US/MPL/2.0/FAQ/), [LGPL 2.1 §6](https://spdx.org/licenses/LGPL-2.1-or-later.html) and the [component notices](../THIRD-PARTY-NOTICES.md#linux-desktop-source-and-permissions).

A recipient can reproduce a desktop with a replacement protocol library in a working copy of the scoped source. The offline registry contains complete original crate archives. Use a matching Rust toolchain and native build prerequisites.

```sh
mkdir local-plasma
tar -xzf registry/wayland-protocols-plasma-0.3.12.crate -C local-plasma --strip-components=1
# Edit the copy under local-plasma, retaining its notices.
cargo --config 'patch.crates-io.wayland-protocols-plasma.path="local-plasma"' \
    build --offline --release --no-default-features -p udfora-desktop
```

For the header curve substitute `sctk-adwaita-0.10.1` and the package name `sctk-adwaita`. Cargo can update the working copy's lockfile for the local path dependency. Keep the initial archive intact. The optional [HEVC decoder](DEPENDENCIES.md#5-heic-distribution) is absent from the beta binaries and their scoped registry. The five synthetic HEIC test inputs remain in the project.

## Türkçe özet

Udfora'nın kendi kodu ve tasarımları GPL sürüm 3 veya sonraki sürümler kapsamındadır. Hak sahibi bu yetkiyi 26 Aralık 2026'da açıkça teyit etti. Önceki Apache-2.0 kopyalarının hakları devam eder. Üçüncü taraf bileşenlerin kendi koşulları geçerlidir. Yerel dönüşüm belgenin lisansını değiştirmez.

İkili dağıtımdan önce aynı sürümün derleme ve kurulum betikleriyle birlikte gerekli kaynaklarını hazırlayın. İndirmeyle dağıtımda alıcıya aynı yerden, eşdeğer erişimle ve ek ücret almadan kaynak erişimi sağlayın. Uygulanabilir bildirimleri ve lisans metinlerini koruyun. İmza, mağaza, patent ve dağıtım koşullarını ayrıca kontrol edin. İlk beta sürümünün dağıtım kapsamı Linux ve Windows ile sınırlıdır.

Apache-2.0 veya MIT'ye geçiş, başka bileşenlerin haklarını değiştirmiyor. Bu nedenle GPL korunuyor. On kaydın bildirimleri tamamlandı. Yedi etkin ve altı yalnız tam kaynak arşivinde bulunan Apple bağlantısının kaynak dağıtım yetkisi ayrıca değerlendirilmelidir. Bu aşamada DMG ile tüm hedefleri içeren arşivi paylaşmayın. Linux ve Windows için ayrılan kaynak paketini, özgün bildirimleri ve yeniden derleme yolunu birlikte sunun.
