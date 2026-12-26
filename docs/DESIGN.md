# Udfora Desktop UI Design Direction

## Identity & Character

Udfora helps Turkish legal and medical professionals prepare sensitive documents for UYAP. The document occupies the largest part of the window. An 8 px spacing rhythm, thin rules and aligned headings separate file selection, page inspection and findings.

## Design Dials

- **ENERGY 1** keeps the document in focus.
- **RHYTHM 2** separates the header, file list, page view and findings.
- **MOTION 1** gives immediate hover, focus and press feedback without decorative animation.

## Palette and reading conditions

The [Udfora mark](../packaging/assets/udfora.svg) uses crimson `#DC1738` and burgundy `#94152F`. Controls use a deeper red on warm white and a lighter red on charcoal. Keep status text and icons distinct from the main action.

| Role | Light | Dark |
|---|---|---|
| Canvas | `#FBF8F3` | `#191819` |
| Surface | `#FFFDFA` | `#1F1D1F` |
| Well | `#F5F0E9` | `#292628` |
| Divider | `#E2D9D3` | `#473E40` |
| Interactive outline | `#806E70` | `#AA9997` |
| Text | `#252326` | `#FCF7F0` |
| Secondary text | `#584F51` | `#C9BFBC` |
| Accent | `#BA1032` | `#FF7E8C` |
| Text on accent | `#FFFFFF` | `#221619` |
| Success | `#166145` | `#98D7BE` |
| Warning | `#81450A` | `#FFCB78` |
| Error | `#972D12` | `#FFA078` |

The [theme tests](../crates/udfora-desktop/src/theme.rs) check a minimum contrast ratio of 4.5 to 1 for the text colors on the three surfaces, and 3 to 1 for interactive outlines. Pair every status color with words. Leave page backgrounds and content colors independent of window theme. The System preference reads Iced's initial system mode and subscribes to changes. On desktops without a theme signal the application starts in light mode. Light and Dark override the signal.

## Converting and checking documents

1. Choose one or more files, or drop them into the window where supported. The native picker remains available via the keyboard. [Iced 0.14 has no native Wayland file-drop event](https://docs.rs/iced/0.14.0/iced/window/enum.Event.html#variant.FileDropped), so Udfora offers the picker there.
2. A new profile starts in **Automatic**. Choosing Editable or Visual Preservation in the main window applies to the next batch. The separate startup preference takes effect when the app next opens, or immediately if the list is empty.
3. Each queued conversion keeps its mode, resolution limit, destination and collision policy. One or two conversions can run concurrently. Jobs targeting the same path wait for one another. Lowering the limit allows active jobs to finish. Stop one job or stop the entire batch. Normal close waits for cancellation, temporary Office work and pending preference or menu writes.
4. The list shows running, queued and saved counts, including a warning about text search for page images. Open a row to inspect the chosen mode and reasons, diagnostics, source pages and saved output. A side-by-side comparison uses local previews. An editable UDF preview estimates pagination. Counts compare the model prepared by Udfora with the UDF read-back. The official editor and the original remain necessary for final review.
5. Saving and opening have separate outcomes. An absent UDF association leaves the saved file intact. Choose **Open folder** and select UYAP Editor with the file manager. Udfora checks saved bytes against the session's in-memory digest before loading an output or handing it to the system. If this check fails, the old preview and success status are cleared. Udfora does not monitor the filesystem between actions.

## Layout and keyboard operation

The target size is 1200 × 700 logical pixels and the minimum is 620 × 460. Udfora asks for the monitor size at startup and reduces the opening size on small displays. Page drawing accounts for changes in display scale. Below 900 px the header switches between **Documents** and **Preview**. From 1180 px findings appear beside the page by default. In narrower windows the findings replace the page while open. At least 900 px of page space enables side-by-side view by default. Users may choose a different view. Control groups wrap, the settings page scrolls, and long file names retain both ends.

Use Command in place of Ctrl on macOS.

| Action | Keys |
|---|---|
| Choose files, convert, stop all | Ctrl+O, Ctrl+Enter, Ctrl+. |
| Settings | Ctrl+, |
| Move focus, activate a control | Tab, Shift+Tab, Enter or Space |
| Move between documents | Up or Down outside the page and text field |
| Move within a focused page | Arrow keys, Space |
| Previous, next, first or last page | Page Up, Page Down, Home, End |
| Scroll Settings or full-width Findings | Page Up, Page Down, Home, End |
| Scroll visible Findings beside the page | Ctrl+Page Up, Ctrl+Page Down |
| Zoom in, zoom out, fit width | Ctrl++, Ctrl+−, Ctrl+0 |
| Open the saved UDF or its folder | Ctrl+Shift+O, Ctrl+Shift+F |
| Dismiss a prompt or return to the previous panel | Escape |

Iced supports software rendering with tiny-skia. Developers can choose it explicitly with `ICED_BACKEND=tiny-skia`. Recheck keyboard focus and layout with a long Turkish name, both themes, a 2× scale factor, the smallest window and a multi-page document after changing these views. Native screen reader and physical multi-monitor coverage require separate tests on the target system.

## Preferences and file manager actions

Only the language, theme, startup mode, image resolution limit (150, 200 or 300 DPI), worker limit (1 or 2), explicit output directory and numbering preference are saved. The list, previews, digests and documents stay out of the preferences file. The native file picker and viewer may maintain their own recent-file lists. Choose **Beside source** to remove a previously stored destination.

| Platform | Private settings location |
|---|---|
| Linux | `$XDG_CONFIG_HOME/udfora/settings.json` or `$HOME/.config/udfora/settings.json` |
| macOS | `$HOME/Library/Application Support/Udfora/settings.json` |
| Windows | `%LOCALAPPDATA%\Udfora\settings.json` |

The initial collision policy keeps the existing file and offers a retry with a numbered name. Automatic numbering is optional. If a custom directory disappears, choose another destination. Stored UNC and device paths are rejected. The OS determines whether a mapped drive or mounted directory is local.

Settings displays the detected LibreOffice installation and [isolation level](LOCAL-RENDERING.md). **Check again** repeats discovery without installing anything. File manager registration is an explicit action for the current user, using the adjacent `udfora` executable. Unix installations require matching executable owners, a root-owned or same-owner directory and no group or world write access to the converter or that directory. Use **Install** again to update menu language. Removal asks for confirmation. [File manager actions](PLATFORM-INTEGRATION.md) run independently of desktop preferences, use Automatic and write next to the source.
