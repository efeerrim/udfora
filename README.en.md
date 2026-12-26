<p align="center">
  <a href="README.md" lang="tr">Türkçe</a> &nbsp; | &nbsp; <strong>English</strong>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/banner-dark.svg">
    <img src="docs/brand/banner-light.svg" alt="Udfora" width="100%">
  </picture>
</p>

<h1 align="center">Your documents stay on your computer. Always.</h1>

<p align="center">
  Right-click Word, PDF, Excel and other files to create <strong>UDF documents</strong> for Türkiye’s UYAP system.<br>
  Udfora is free, open source and works offline. No account required.
</p>

<p align="center">
  <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-x86_64-setup-unsigned.exe"><img src="docs/brand/win-en.svg" width="336" alt="Download for Windows · x64 · EXE"></a><br>
  <sub><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-aarch64-setup-unsigned.exe">ARM64&nbsp;installer</a> · <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-x86_64-portable-unsigned.zip">Portable&nbsp;x64</a> · <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/Udfora-0.1.0-beta.1-aarch64-portable-unsigned.zip">Portable&nbsp;ARM64</a></sub>
</p>

<p align="center">
  <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.deb"><img src="docs/brand/pardus-en.svg" width="336" alt="Download for Pardus · x64 · DEB"></a>
  <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.deb"><img src="docs/brand/deb-en.svg" width="336" alt="Download for Ubuntu / Debian / Linux Mint · x64 · DEB"></a><br>
  <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-x86_64.rpm"><img src="docs/brand/rpm-en.svg" width="336" alt="Download for Fedora · x64 · RPM"></a>
  <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-amd64.tar.gz"><img src="docs/brand/linux-en.svg" width="336" alt="Download for Other Linux Distributions · x64 · tar.gz"></a><br>
  <sub>Linux ARM64 &nbsp; <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-arm64.deb">DEB&nbsp;(incl.&nbsp;Pardus)</a> · <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-aarch64.rpm">Fedora&nbsp;RPM</a> · <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-arm64.tar.gz">Other&nbsp;Linux</a></sub>
</p>

<p align="center">
  <strong>macOS — In progress</strong><br>
  There is no macOS download yet.
</p>

<p align="center">
  <strong><a href="docs/USAGE-EN.md">Illustrated installation guide</a></strong> · <a href="https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.1">v0.1.0-beta.1</a> · <a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/SHA256SUMS">Checksums (SHA-256)</a>
</p>

**Which download do I need?** The large **x64** buttons suit most Intel and AMD computers. If your system information says **ARM64** or **aarch64**, use the smaller ARM64 link. [Pardus 25](docs/USAGE-EN.md#pardus-25) uses the same DEB as Debian.

**Packages are unsigned.** If your system blocks installation, keep its security settings in place. Windows x64 and ARM64 [passed automated tests](https://github.com/efeerrim/udfora/actions/runs/52000262990). Installation and right-click actions still need physical device checks on both Windows architectures and on Linux ARM64.

## Right-click to convert to UDF

You can select one or several files with the Udfora window closed. Here, Udfora saves a UDF copy next to the original Word file on Pardus.

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/context-en.png">
  <img src="docs/images/context-en.gif" alt="In Pardus, right-click the document, choose Send To and Convert to UDF. The UDF appears next to the original DOCX." width="100%">
</picture>

[Replay the conversion](docs/images/context-en.gif) · [View a still image of the menu](docs/images/context-en.png)

## Three steps to your first UDF

1. **Select a document.** Try a short example with no personal information. If the command is missing, [enable the context menu](docs/USAGE-EN.md#context-menu).
2. **Right-click and choose “Convert to UDF”.** Udfora chooses a conversion method automatically. Select **Convert to UDF and Open** to view the result straight away.
3. **Compare the files.** The new UDF appears next to the original. Udfora preserves the original and any existing UDF with that name. Before signing or submitting, check every page, amount, measurement, table and image in the official UYAP Document Editor.

### The original and UDF side by side

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/preview-dark-en.png">
  <img src="docs/images/preview-light-en.png" alt="Udfora showing a Word file beside its editable UDF preview with Automatic selected." width="100%">
</picture>

The app estimates page layout. Use **Show findings** to read warnings and check the final file in the official editor.

## Supported files

This version accepts **16 file families**, including the conditional options below.

| Document | File types | What to check |
| --- | --- | --- |
| Word and text | DOCX, DOC, ODT, RTF, TXT, HTML | Fonts and page breaks can change. |
| PDF | PDF | Scanned pages can be preserved as images. Udfora does not recognize text in scans. |
| Excel and spreadsheets | XLSX, XLS, ODS | Check stored values, decimal separators and the print area. |
| Images | PNG, JPEG, TIFF, BMP, WebP | Check size and orientation. HEIC and HEIF are off in these packages. |
| Apple Pages | Pages | Manually choose **Visual Preservation** to use an embedded PDF preview. The preview may be outdated or incomplete. |

For DOC, XLS and some complex layouts, install [LibreOffice](docs/USAGE-EN.md#libreoffice) locally. Udfora never downloads missing software.

## Privacy and document checks

A court filing can contain a home address. A medical report can identify a patient. **Udfora never uploads documents to a server.** Conversion happens on your own computer, without cloud processing, internet access or an account. There is no telemetry or user tracking.

- Udfora creates a separate file and checks its structure and content before saving. Automatic mode stops if required checks fail.
- Choose a local folder outside synced storage for sensitive documents. Other applications can have their own network and history settings. [Privacy details](SECURITY.md) · [LibreOffice isolation and limits](docs/LOCAL-RENDERING.md)

## Frequently asked questions

**Can I edit text in the UDF?**

Automatic mode keeps text editable when possible. For complex layouts it may preserve pages as images. Text in those images cannot be searched or edited. [Compare conversion methods](docs/USAGE-EN.md#conversion-methods)

**The UDF was saved but didn’t open. What should I do?**

Find the new file in its folder, right-click and choose **Open with**. Select the UYAP Document Editor. Udfora leaves your default application unchanged.

**Is this an official app? Does it sign documents?**

Udfora is a free, independent open-source project. It has no official certification or affiliation with Türkiye’s Ministry of Justice or UYAP. It does not sign documents or transfer existing signatures. We have yet to [verify signing with a physical card](https://github.com/efeerrim/udfora/issues/4).

**What if a page or value looks different?**

Stop before signing or submitting. Complex tables and full-page photos can shift. [Report the problem](https://github.com/efeerrim/udfora/issues/new/choose) using a made-up example. Keep real documents, file paths and personal information private.

<details>
<summary><strong>Install from a Linux terminal</strong> · Optional</summary>

Run just the block for your distribution in Bash **as a regular user**. It detects the architecture, downloads v0.1.0-beta.1 from GitHub and verifies the [SHA-256 checksum](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/SHA256SUMS) before installing. Downloading requires internet access, `curl` and `sha256sum`. Packages are unsigned. Stop if your system requires a signature.

Linux packages require glibc 2.39 or later. APT and DNF resolve system dependencies. After installation, select **Settings → Context menu → Install**.

### Pardus 25, Debian, Ubuntu and Linux Mint

```bash
(
  set -eu
  case "$(dpkg --print-architecture)" in
    amd64) cpu=amd64; sha=6f2fd247daded50e77f51d03f0956b4b444d8df35026ea318718a74df6a8794c ;;
    arm64) cpu=arm64; sha=01413b1780c64c408d2eb65ddbe30c5094632db2a56d02cea7a44f35e67d6311 ;;
    *) echo "No package is available for this architecture." >&2; exit 1 ;;
  esac
  work=$(mktemp -d)
  trap 'rm -rf -- "$work"' EXIT
  cd "$work"
  base=https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1
  pkg="udfora-0.1.0-beta.1-linux-$cpu.deb"
  curl -q --proto '=https' --proto-redir '=https' -fL -o "$pkg" "$base/$pkg"
  printf '%s  %s\n' "$sha" "$pkg" | sha256sum --check -
  sudo apt install "./$pkg"
)
```

### Fedora

```bash
(
  set -eu
  case "$(rpm --eval '%{_arch}')" in
    x86_64) cpu=x86_64; sha=2dd6de31143ea3ef6cb31562feac23d96b953e6221fd3882b6207eb04748c14b ;;
    aarch64) cpu=aarch64; sha=93c7a24c7c28d06b743acca19204716a06bd23190184ebe3105438c8a84b5f22 ;;
    *) echo "No package is available for this architecture." >&2; exit 1 ;;
  esac
  work=$(mktemp -d)
  trap 'rm -rf -- "$work"' EXIT
  cd "$work"
  base=https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1
  pkg="udfora-0.1.0-beta.1-linux-$cpu.rpm"
  curl -q --proto '=https' --proto-redir '=https' -fL -o "$pkg" "$base/$pkg"
  printf '%s  %s\n' "$sha" "$pkg" | sha256sum --check -
  sudo dnf install "./$pkg"
)
```

### Other Linux distributions

This method installs for your account and adds the menu commands. Check your software manager for `shared-mime-info`, `xdg-utils`, Fontconfig, X11/Wayland, xkbcommon and desktop notification tools. You need GNU tar and gzip. [Update and uninstall](docs/LINUX.md#english)

```bash
(
  set -eu
  command -v update-mime-database >/dev/null || { echo "Install shared-mime-info first."; exit 1; }
  [ "$(getconf LONG_BIT)" = 64 ]
  case "$(uname -m)" in
    x86_64) cpu=amd64; sha=bdfaa5a7a3a3522a9ca8541ca5d9f4389a0f9f479092e398cc244cccd527323e ;;
    aarch64) cpu=arm64; sha=1ea6b35c278d1bd824f76ee5e9d398ad30df68419b202479c4c19da8da5c71e9 ;;
    *) echo "No package is available for this architecture." >&2; exit 1 ;;
  esac
  work=$(mktemp -d "$HOME/.udfora-install.XXXXXXXX")
  trap 'rm -rf -- "$work"' EXIT
  cd "$work"
  base=https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1
  pkg="udfora-0.1.0-beta.1-linux-$cpu.tar.gz"
  curl -q --proto '=https' --proto-redir '=https' -fL -o "$pkg" "$base/$pkg"
  printf '%s  %s\n' "$sha" "$pkg" | sha256sum --check -
  tar -xzf "$pkg"
  "./${pkg%.tar.gz}/install.sh"
)
```

</details>

## For developers

The native Iced desktop app, command line and file-manager actions share one Rust conversion engine.

[Build and CLI guide](docs/DEVELOPMENT.md) · [Architecture](docs/ARCHITECTURE.md) · [Format limitations](docs/DEVELOPMENT.md#conversion-and-limitations) · [Tests](docs/TESTING.md) · [Release notes](docs/RELEASE-NOTES.md#english)

## License and contributions

Udfora is available under the [GNU GPL version 3 or later](LICENSE), without warranty. Earlier grants and [third-party notices](THIRD-PARTY-NOTICES.md) remain in effect.

[Matching Linux and Windows source](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/udfora-0.1.0-beta.1-linux-windows-source.tar.gz) · [Contributing](CONTRIBUTING.md) · [Report a security issue privately](SECURITY.md)
