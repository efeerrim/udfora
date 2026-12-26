# Your first conversion with Udfora

[Türkçe](USAGE-TR.md) · [Formats and limitations](../README.md#conversion-and-limitations) · [Test status](PHASE-05.md)

Start with a short, synthetic document in a local folder. A UTF-8 text file containing “İşlem 100,00 TL” and “Ölçüm 0,025” on separate lines makes it easy to check special characters and decimal values.

## Install

Get a [Linux or Windows package](https://github.com/efeerrim/udfora/releases/tag/v0.1.0-beta.1) and compare it with [SHA256SUMS](https://github.com/efeerrim/udfora/releases/download/v0.1.0-beta.1/SHA256SUMS). These builds have no publisher signature. Linux ARM64 and Windows on both architectures are experimental. Respect any installation block.

- On [Linux](LINUX.md), open the DEB or RPM for your distribution and processor with the package manager. In Udfora select **Settings → Context menu** and install the commands. The per-user archive registers them during installation.
- On [Windows](../packaging/windows/README.md), use the per-user installer or extract the entire portable ZIP and open `udfora-desktop.exe`. In Windows 11 choose **Show more options**. Testing in a native Windows session is still needed.
- [macOS](../packaging/macos/README.md) remains available in source. No DMG is distributed in this beta.

Converting files requires no account, internet connection, Python or Java configuration. **Settings** shows which local components were detected. Both DOC and XLS and the visual conversion of Office files need separately installed LibreOffice filters. Install Writer and Calc from a trusted source if needed, then select **Check again**. Udfora never downloads a missing component. The HEIC/HEIF decoder is omitted from these test packages.

## Convert from the file manager

1. Close Udfora. Select one or more local documents. In Dolphin look under **Udfora**, in Nautilus or Caja under **Scripts**, and in Thunar under **Send To**. Nemo lists both commands directly.
2. **Convert to UDF** chooses a mode automatically and saves beside each original. If the destination already exists, that file is kept. Open the desktop application to choose a numbered copy.
3. **Convert to UDF and Open** also asks your system's UDF viewer to open a checked result. If the file was saved but opening failed, use **Open With** on the saved file and choose the official UYAP Document Editor or another UDF viewer.
4. Check each outcome. Use the desktop queue for large selections. A single batch opens at most five results. Classic Explorer may launch a separate process per file.

## Choose a mode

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
