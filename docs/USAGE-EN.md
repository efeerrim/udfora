# Install Udfora and convert your first document

[Türkçe](USAGE-TR.md) | **English** · [Home](../README.en.md) · [Supported files](../README.en.md#supported-files)

[Windows](#windows-10-and-11) · [Pardus](#pardus-25) · [Ubuntu, Debian and Mint](#ubuntu-debian-and-linux-mint) · [Fedora](#fedora) · [Other Linux](#other-linux-distributions) · [Context menu](#context-menu)

Check **Settings → System → About → System type** on Windows or **System Information** on Linux.

- **x64** suits most Intel and AMD computers. Look for `amd64` or `x86_64` in the filename.
- Choose **ARM64** only if you see ARM64 or `aarch64` in your system information. There are no 32-bit packages.

> [!IMPORTANT]
> The v0.1.0-beta.2 packages are **unsigned**. Stop if your computer or organization blocks installation. Leave security controls in place. A [SHA-256 checksum](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/SHA256SUMS) can detect a changed file but cannot authenticate its publisher. See [test coverage](#test-coverage) for Windows and Linux ARM64.

## Windows 10 and 11

<a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/Udfora-0.1.0-beta.2-x86_64-setup-unsigned.exe"><img src="brand/win-en.svg" width="336" alt="Download for Windows · x64 · EXE"></a><br>
<small><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/Udfora-0.1.0-beta.2-aarch64-setup-unsigned.exe">Download for ARM64 · EXE</a></small>

<kbd>Downloads</kbd> → <kbd>setup-unsigned.exe</kbd> → <kbd>Start</kbd> → <kbd>Udfora</kbd>

1. Double-click the download ending in `setup-unsigned.exe`. The installer works on your account only.
2. Keep **Explorer right-click commands** selected. If your organization disallows them, clear that option and use the desktop app.
3. Right-click a sample file. On Windows 11 choose **Show more options** first. Select **Convert to UDF**.

For portable use, download the [x64 ZIP](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/Udfora-0.1.0-beta.2-x86_64-portable-unsigned.zip) or [ARM64 ZIP](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/Udfora-0.1.0-beta.2-aarch64-portable-unsigned.zip). Select **Extract All** into an empty folder and open `udfora-desktop.exe`. Remove any context menu actions you installed before moving the folder. [Updates and removal](../packaging/windows/README.md#english)

## Pardus 25

<a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-amd64.deb"><img src="brand/pardus-en.svg" width="336" alt="Download for Pardus · x64 · DEB"></a><br>
<small><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-arm64.deb">Download for ARM64 · DEB</a></small>

<kbd>Downloads</kbd> → <kbd>.deb</kbd> → <kbd>Pardus Package Installer</kbd> → <kbd>Install</kbd>

1. Double-click the DEB. If it opens in an archive manager, right-click and choose **Open With → Pardus Package Installer**.
2. Check for **udfora** and version **0.1.0~beta.2**. Select **Install** if your system permits it.

   ![Pardus Package Installer with the Install button below the Udfora version](images/pardus-install-en.png)

3. Open Udfora from the applications menu and [add the context menu commands](#context-menu). Close the window and right-click a sample document.

| Desktop | Where to click |
| --- | --- |
| Xfce · Thunar | **Send To → Convert to UDF** |
| GNOME · Files | **Scripts → Convert to UDF** |

![The two Udfora commands under Send To in Thunar](images/context-en.png)

**Pardus 23** has an older system library than this package requires. Do not force installation or replace the system library manually. [Pardus versions](https://pardus.org.tr/surumler/) · [Package Installer](https://apps.pardus.org.tr/app/pardus-package-installer)

## Ubuntu, Debian and Linux Mint

<a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-amd64.deb"><img src="brand/deb-en.svg" width="336" alt="Ubuntu / Debian / Linux Mint · x64 · DEB"></a><br>
<small><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-arm64.deb">Download for ARM64 · DEB</a></small>

<kbd>Downloads</kbd> → <kbd>.deb</kbd> → <kbd>Software manager</kbd> → <kbd>Install</kbd>

Double-click the DEB. If needed, use **Open With** to select your package installer. Allow the system to handle dependencies. Then [add the context menu commands](#context-menu). Linux packages require **glibc 2.39** or later. [Debian 13](https://packages.debian.org/trixie/libc6) and [Ubuntu 24.04](https://packages.ubuntu.com/noble/libc6) meet this minimum. On older systems, stop if the package manager reports a missing dependency.

## Fedora

<a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-x86_64.rpm"><img src="brand/rpm-en.svg" width="336" alt="Download for Fedora · x64 · RPM"></a><br>
<small><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-aarch64.rpm">Download for ARM64 · RPM</a></small>

<kbd>Downloads</kbd> → <kbd>.rpm</kbd> → <kbd>Discover or Software</kbd> → <kbd>Install</kbd>

Double-click the RPM to open the software manager. Stop if it refuses unsigned packages. After installation, [enable the commands](#context-menu). Right-click in KDE Dolphin and look under **Udfora**, or choose **Scripts** in GNOME Files.

## Other Linux distributions

<a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-amd64.tar.gz"><img src="brand/linux-en.svg" width="336" alt="Other Linux Distributions · x64 · tar.gz"></a><br>
<small><a href="https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.2/udfora-0.1.0-beta.2-linux-arm64.tar.gz">Download for ARM64 · tar.gz</a></small>

<kbd>.tar.gz</kbd> → <kbd>Extract Here</kbd> → <kbd>install.sh</kbd> → <kbd>Run as a Program</kbd>

Extract the archive into an empty folder. Run `install.sh` inside the extracted folder **as a regular user**. This method adds the menu commands for you. If your file manager cannot run scripts or you need additional components, see the [Linux guide](LINUX.md#english). Use one installation method per account.

## macOS — In progress

There is no macOS download yet. [Mac development notes](../packaging/macos/README.md)

## Context menu

Select **Settings → Context menu → Install** in Udfora. Install the commands again after switching languages. Reopen the file manager if needed. Choose **Remove** here before uninstalling Udfora.

![Udfora’s Context menu setting with Install and Remove buttons](images/menu-en.png)

## LibreOffice

You need LibreOffice Writer and Calc on your computer for older DOC and XLS files, some previews and Visual Preservation of Office files. Use your organization’s software manager or [LibreOffice’s own website](https://www.libreoffice.org/download/download-libreoffice/), then select **Settings → LibreOffice → Check again**. Udfora does not download components. You do not need to configure Java or Python for conversion.

## First conversion

Create a short text file in a local folder outside synced storage. Try two lines such as “Amount 100.00” and “Measurement 0.025”. Leave out actual medical, legal and identifying information.

1. Close Udfora. Select one or more local documents. In Dolphin look under **Udfora**, in Nautilus or Caja under **Scripts**, and in Thunar under **Send To**. Nemo lists both commands directly.
2. **Convert to UDF** chooses a mode automatically and saves beside each original. If the destination already exists, that file is kept. Open the desktop application to choose a numbered copy.
3. **Convert to UDF and Open** also asks your system's UDF viewer to open a checked result. If the file was saved but opening failed, use **Open With** on the saved file and choose the official UYAP Document Editor or another UDF viewer.
4. Check each outcome. Use the desktop queue for large selections. A single batch opens at most five results. Classic Explorer may launch a separate process per file.

## Conversion methods

| Mode | What to expect |
| --- | --- |
| **Automatic** | Tries to preserve editable content. It can choose page images or decline a document when it detects risks. Read the selected mode and reasons in Findings. |
| **Editable** | Keeps supported text and table structure. Fonts, line breaks and pagination can change. A scan without text cannot produce editable content. |
| **Visual Preservation** | Stores page images. Their text cannot be searched or edited. Automatic resolution adjustment may reduce the detail of large documents. Inspect small digits and margins. |

An explicit mode remains in effect. Use the offered retry button only if you choose to try another mode. Pages requires a PDF preview in the archive and an explicit Visual request. Such a preview may be incomplete or out of date.

If **A character may be missing in print** appears, conversion stops. Export a PDF from the source application. Zoom in and inspect symbols, amounts and units. A character may copy correctly even when it appears as an empty box. Convert only a PDF you have verified.

## Convert and compare in the desktop app

Choose **Add documents** or drag files into the window where supported. On Wayland use **Ctrl+O** to open the picker. In the GNOME test AT-SPI exposed this dialog but none of the Iced window controls. Start conversion and follow each row. You can stop one job or the whole batch. Already saved files stay on disk. In **Settings**, choose the language, system/light/dark theme, startup mode, output folder, collision policy, quality limit and number of workers. Use one worker for large files. The file-manager commands always use Automatic and the source directory.

Review **Source** and **UDF** side by side. Read **Findings** before relying on a result. Local pagination can be approximate. Choose **Open UDF** and compare the page sequence, text, amounts, decimal signs, footnotes, signature areas, tables and pictures in the official editor. A printout can already clip content before Udfora receives it. If you see a difference, inspect a separate copy of the source before proceeding.

| Action | Keys |
| --- | --- |
| Choose files, convert, stop | Ctrl+O, Ctrl+Enter, Ctrl+. |
| Settings, back | Ctrl+, and Escape |
| Focus and activation | Tab, Shift+Tab, Enter or Space |
| Page and zoom | Page Up/Down, Ctrl + plus/minus, Ctrl+0 |
| Open saved file or folder | Ctrl+Shift+O, Ctrl+Shift+F |

Use Command on macOS. Udfora creates unsigned files. Follow [the separate official signing process](SIGNING.md). Udfora never requests a PIN. The selected destination can be stored in preferences. File pickers, viewers and operating systems can maintain their own history. Read the [local isolation limits](LOCAL-RENDERING.md) before processing confidential information.

## Test coverage

- **Pardus 25.2 x64** opened the second beta’s DEB in Package Installer in an isolated environment. APT resolved its dependencies. The desktop app and CLI extracted from that package produced identical UDF files from a sample text. We did not test graphical authorization, physical hardware, Wayland or ARM64 in this environment. [Context menu tests from the first beta](LINUX.md#pardus-252)
- **Windows x64, Windows ARM64 and Linux ARM64** · [Automated checks](https://github.com/efeerrim/udfora/actions/workflows/ci.yml). Physical device checks are still needed for installation and file-manager commands. [Other Linux tests](LINUX.md#targeted-phase-05-checks)
