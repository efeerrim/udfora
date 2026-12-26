# Distribution · Dağıtım

[Udfora v0.1.0-beta.1](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.1) covers Linux and Windows. All packages are **unsigned**. See the [installation instructions](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/INSTALL.txt), [beta notes](RELEASE-NOTES.md), [earlier device results](PHASE-05.md), [licensing record](LICENSING.md) and [line-by-line review](../LICENSES/third-party/ASSESSMENT.tsv).

## Checking the first public beta

1. Download [SHA256SUMS](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/SHA256SUMS) and the desired files from the same release. Compare each file's SHA-256 with its row. The listed hashes cover the uploaded assets, excluding the checksum file itself.
2. Use [the Linux and Windows source archive](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-windows-source.tar.gz) for offline reconstruction. It contains the exact project files, build scripts and a scoped Cargo registry. GitHub's automatic source snapshots contain only project files. Both omit the Apple dependency sources under review. The macOS project code remains available for development.
3. For the package checks below, start from [the tagged tree](https://github.com/efeerrim/udfora/tree/64a1fdc9c5ef45a6c93cdfe4ab39d7fcf450eef4) and use the original staging names. The tag preserves the build inputs, including the preparation notes that predate publication. For current installation instructions and CI tests use `main`. Its CLI collision test compares native paths. The original beta test compares strings with a fixed slash, so it reports a mismatch for equivalent Windows paths. The correction affects only the test and leaves the shipped CLI code unchanged.

Only the following four asset names changed for GitHub. The bytes, package identities and native version fields are unchanged.

| Release asset | Original staging path |
| --- | --- |
| `udfora-0.1.0-beta.1-linux-aarch64.rpm` | `linux-arm64/udfora-0.1.0~beta.1-1.aarch64.rpm` |
| `udfora-0.1.0-beta.1-linux-arm64.deb` | `linux-arm64/udfora_0.1.0~beta.1_arm64.deb` |
| `udfora-0.1.0-beta.1-linux-x86_64.rpm` | `linux-x64/udfora-0.1.0~beta.1-1.x86_64.rpm` |
| `udfora-0.1.0-beta.1-linux-amd64.deb` | `linux-x64/udfora_0.1.0~beta.1_amd64.deb` |

## 1. Freeze the inputs

Use a reviewed source tree and a private staging directory outside it. Never archive a working directory wholesale. Record the workspace version, exact source manifests, Cargo.lock, target triples, OS and SDK versions, Rust and linker versions, Rust features, packaging tools and their licenses. Make any version change in the workspace and the Windows application manifest together. Do not put keys, credentials, test logs or material from the local evidence archive in the tree. Review the allowlist even for new files with permitted extensions.

The beta uses version 0.1.0-beta.1, Rust and Cargo 1.100.1, the release profile and `--no-default-features`. The two Windows payloads used GNU x64 and GNU LLVM ARM64, MinGW resources, timestamp-free linking and NSIS 3.09. The normal Windows build scripts use MSVC. Changes of compiler, ABI, SDK or archiver require fresh measurements. A universal Mac image requires both Darwin target libraries and Apple tools. The Linux RPM and DEB require suitable native package tools. Use the [CI prerequisites](../.github/workflows/ci.yml) and [three test tiers](TESTING.md). Manual packaging jobs depend on the CI gates and run only when dispatched. No remote run is implied.

Use [the version helper](../scripts/package-version.sh) for package names. Debian and RPM use `0.1.0~beta.1` so they can be upgraded to 0.1.0. Windows uses `0.1.0.1` in numeric fields. The Mac marketing version is `0.1.0`, bundle build `1`. Every CLI and distribution label retains the full Cargo version. Do not mix the older private 0.1.0 packages with this set.

## 2. Assemble matching source

These commands are for maintainers on Linux with GNU tar, gzip, GNU coreutils and Rust. Start from the root of a clean reviewed checkout. Use a new directory outside the project. Network access is needed to populate an empty build cache and refresh advisories. All packaging steps use local inputs.

```bash
set -euo pipefail
umask 077
export SOURCE_DATE_EPOCH=1798243200
stage=$(mktemp -d)
cargo fetch --locked
UDFORA_REQUIRE_LIBREOFFICE=1 scripts/check.sh full
scripts/source-package.sh --manifest > "$stage/PROJECT-SHA256SUMS"
scripts/package-notices.sh "$stage/notices"
mkdir "$stage/limited"
scripts/source-package.sh --linux-windows "$stage/limited/source"
(cd "$stage/limited/source" && sha256sum --check SHA256SUMS)
```

The Linux and Windows tarball contains all project inputs, original crate archives, a [Cargo local registry](https://doc.rust-lang.org/cargo/reference/source-replacement.html#local-registry-sources) and toolchain details. The six target filters cover GNU Linux x64 and ARM64, GNU Windows x64, GNU LLVM Windows ARM64 and MSVC Windows x64 and ARM64. The union has 414 external versions. An empty Cargo cache also requires [13 resolver inputs](../LICENSES/third-party/resolver.tsv) for Windows. These are manifest lookups and need not be linked. All 427 archives are verified against Cargo.lock. Public index records for all 523 versions let Cargo resolve the original cross-platform lockfile without including the remaining source archives.

The [registry receipt](../LICENSES/third-party/linux-windows.tsv) pins Cargo.lock and the digest of the C-locale path-sorted `sha256sum` list of `.cargo/config.toml` and every file in `registry`. The [registry check](../scripts/check-registry.sh) independently rejects a held crate or HEVC decoder in this scope. To update the receipt after a dependency change, review the six resolution graphs, added sources, licensing and cold-cache behavior. Generate a fresh inventory, inspect every change in the receipt and only then record its digest. An incompatible sparse cache format stops assembly.

For the private all-platform laboratory only, run `scripts/source-package.sh "$stage/full/source"` after creating `"$stage/full"`. It uses `cargo vendor --versioned-dirs` for all 523 external packages. This source includes the Apple binding code under review and the optional decoder. **Do not distribute the full archive or the Mac package.** See [scope decisions](LICENSING.md#pinned-distribution-review). A project-only Git snapshot contains neither registry nor vendor archives.

### Offline reconstruction

Check the archive against the trusted receipt before extraction. No Cargo fetch is needed in the extracted directory. The clean Cargo home must be separate from the source.

```bash
cd "$stage"
tar -xzf limited/source/udfora-0.1.0-beta.1-linux-windows-source.tar.gz
cd udfora-0.1.0-beta.1-source
sha256sum --check --quiet PROJECT-SHA256SUMS
export CARGO_HOME="$stage/empty-cargo" CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=3
scripts/package-rust.sh build --frozen --release --no-default-features -p udfora-cli -p udfora-desktop
scripts/package-rust.sh verify target/release/udfora target/release/udfora-desktop
target/release/udfora --version
```

To rebuild installers from the limited tree, keep the full reviewed notice directory from the matching binary and use it as `UDFORA_NOTICES_DIR`. The notice generator itself intentionally requires access to the complete dependency set. On Windows supply the matching separate toolchain notices as documented in the [Windows guide](../packaging/windows/README.md). [Library replacement](LICENSING.md#preparing-the-source-locally) is supported in a writable copy.

### Comparing Linux x64 executables

The local registry key can depend on the extraction path. For a byte comparison on the original toolchain, use a fresh extraction, the same native libraries, the same compiler and an empty Cargo home. Run this alternative immediately after exporting the environment above, before starting the build. The last remap normalizes registry source locations in compiler strings. No cache content is modified by the remap.

```bash
cargo metadata --format-version 1 --no-default-features --frozen --filter-platform x86_64-unknown-linux-gnu -q >/dev/null
roots=("$CARGO_HOME"/registry/src/*)
test "${#roots[@]}" = 1
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build/home"$'\x1f'"--remap-path-prefix=$(pwd -P)=/build/udfora"$'\x1f'"--remap-path-prefix=$CARGO_HOME=/build/cargo"$'\x1f'"--remap-path-prefix=${roots[0]}=/build/cargo/registry/src/index.crates.io-1949cf8c6b5b557f"
cargo build --frozen --release --no-default-features -p udfora-cli -p udfora-desktop
scripts/package-rust.sh verify target/release/udfora target/release/udfora-desktop
sha256sum target/release/udfora target/release/udfora-desktop
```

Compare executable hashes with the extracted binaries. Compare a synthetic conversion separately. Record any differences. Toolchain changes, packaging timestamps and signing can change the bytes.

## 3. Build and test each target

Run on the indicated local host with a fresh destination. The examples below show x64 for Linux and Windows. Use another clean build directory on ARM64. The user installing Udfora does not need these commands.

| Host | Assembly | Verification |
| --- | --- | --- |
| [Linux](LINUX.md) | `UDFORA_LINUX_PACKAGES=both packaging/linux/build.sh private-build` | `packaging/linux/test.sh private-build`, then `packaging/linux/test-deb.sh private-build` where supported. Test DNF, RPM file verification and removal in a disposable RPM system. |
| [Windows](../packaging/windows/README.md) | In Git Bash with the SDK, NSIS and its license available, run `packaging/windows/build.sh private-build x86_64` or substitute `aarch64`. | Run [the Windows checklist](../packaging/windows/DEVICE-CHECK.md) in a test account. Check setup and ZIP independently, including SmartScreen, long paths, single and multi-selection, UDF associations and rollback. |
| [macOS](../packaging/macos/README.md) | `packaging/macos/build.sh private-build universal` | `UDFORA_TEST_AUTOMATOR=1 packaging/macos/test-bundle.sh private-build` in a dedicated test session. Record Gatekeeper's decision, test actual Finder commands and repeat on Intel. |

Use the same compiler and dependencies, fixed epoch and clean input set to compare builds. Compare payload files separately from containers. A repeated Windows packaging run with identical input binaries produced identical checksums. Rebuilding in a vendored source layout can change executable bytes. DMG, DEB, RPM and signed output are not claimed to be bit-reproducible.

## 4. Check the delivery directory locally

Keep each platform's SHA256SUMS next to its files. The scoped tree has exactly `source`, `linux-x64`, `linux-arm64`, `windows-x64` and `windows-arm64`. It can include the generated top-level index. No DMG, all-target archive or test kit belongs there. Use the same frozen project manifest for the entire set.

```bash
set -euo pipefail
packages="$stage/limited"
scripts/source-package.sh --manifest | cmp - "$stage/PROJECT-SHA256SUMS"
index=$(mktemp)
scripts/verify-dist.sh --linux-windows "$packages" --check-holds > "$index"
(cd "$packages" && sha256sum --quiet --check "$index")
install -m 600 "$index" "$packages/SHA256SUMS"
rm -- "$index"
```

For the independent private full tree include the full source, all four Linux and Windows groups and `macos` with the DMG. An optional `checks` group holds all three test kits. Omit `--linux-windows` for both commands. The integrity-only invocation can generate the local receipt. Running `scripts/verify-dist.sh "$stage/full" --check-holds` must exit 3 while Apple source rights remain open. No alternate Mac source is accepted for a beta. Preserve earlier device builds with their original matching source.

The [verifier](../scripts/verify-dist.sh) compares expected paths, package digests, the actual project files in the archive and the limited registry if applicable. These checks cover consistency. Separately inspect the actual package payloads, architecture, toolchain notices, feature choices and clean installation. A checksum alone cannot authenticate a publisher.

## 5. Release decision

- The [read-only workflow](../.github/workflows/release.yml) accepts a version and scope. It runs the [CI gates](../.github/workflows/ci.yml) and a private build rehearsal on the same revision. Remote results require an actual run. It cannot upload a package, sign, tag or publish. Public distribution always needs separate authorization.
- Preserve all required notices. Offer [matching source](LICENSING.md) to recipients from the same download location with equivalent access at no extra charge. A Git link alone omits third-party code and cannot stand in for the scoped tarball.
- The beta omits HEVC. A future decoder build requires [patent review](DEPENDENCIES.md#5-heic-distribution). Do not advertise physical printing, signatures or native platform behavior without direct observations.

## Türkçe özet

İlk beta için [Linux ve Windows kaynak arşivini](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-windows-source.tar.gz) kullanın. GitHub'ın otomatik arşivlerinde çevrimdışı derleme için gereken bağımlılıklar yoktur. Etiket, paketlerin derlendiği kaynakları ve o tarihteki hazırlık notlarını korur. Güncel indirme bilgileri ve testler için `main` dalına bakın. Etiketteki CLI testinde sabit eğik çizgi nedeniyle Windows yolları eşdeğer olsalar bile karşılaştırma başarısız olur. `main` dalındaki düzeltme yalnız testteki karşılaştırmayı değiştirir. Tüm paketleri aynı kaynak listesinden üretin. Linux ve Windows için `--linux-windows` ile hazırlanan arşivi ve paketleri birlikte doğrulayın. Özgün bildirimleri koruyun. Aynı kaynağa indirme sırasında ek ücret olmadan erişim sağlayın. Apple kaynak hakları incelenene kadar tüm hedeflerin kaynak arşivini ve DMG'yi paylaşmayın. Özetler yayıncı kimliğini doğrulamaz. İş akışı yayın yapmaz.
