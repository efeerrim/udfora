# File-manager integration

The CLI provides per-user menu installation and removal. Udfora installs no daemon, leaves the default UDF association intact and does not require the desktop application to be open. The integration launches a short-lived CLI process when invoked.

```sh
udfora --lang tr menu install
udfora menu uninstall
# Generate the descriptors without registering them
udfora menu export --system linux --program /opt/udfora/udfora menu-files
udfora menu export --system macos --program /Applications/Udfora.app/Contents/MacOS/udfora finder-files
udfora menu export --system windows --program 'C:\Program Files\Udfora\udfora.exe' explorer-files
```

Install from the final location of the CLI. Reinstall after moving it. The generator quotes the executable for the target shell, passes files as arguments and puts `--` before user file names. Uninstallation uses known menu files and keys. Content belonging to a different application is protected.

| Turkish | English | Command before the file arguments |
| --- | --- | --- |
| UDF'ye dönüştür | Convert to UDF | `udfora convert --mode auto --lang tr --notify --` |
| UDF'ye dönüştür ve aç | Convert to UDF and Open | `udfora convert --mode auto --lang tr --open --notify --` |

English launchers pass `--lang en`. Install commands from **Settings → Context menu**, or use the commands above. Keep the two executables together in the final folder.

- The source folder and Auto are fixed for both actions. A pre-existing destination blocks that file. Progress is reported for slower jobs. Notifications summarize the outcome, including lost text search or editing. The commands do not run a permanent process.
- Explicit user choices in the main window remain independent. Auto does not opt into a degraded copy. A refusal never triggers the opener. Before handoff, the program compares the saved UDF with a digest of the bytes that passed validation.
- Linux verifies the UDF-specific MIME type and default application before sending each request. The two queries share a six-second budget. A lookup failure leaves the UDF saved. A successful lookup is followed by a fresh check of the saved bytes. The viewer ultimately opens a path, so keep the destination private and avoid concurrent edits.
- Opening is a separate outcome. A failed handoff keeps the file. The CLI returns 1 for a single opening failure and 10 for a batch containing failures. Check `open_failed_count` and per-file outcomes in JSON. A successful handoff means that the operating system accepted a request. The viewer can still fail while loading the file. Choose **Open With** to configure a viewer.
- A single batch opens at most five checked results. Windows classic Explorer can split selections into independent invocations. Its menu conversions share two per-user file locks with bounded waiting. The zero-length lock files contain no document path or text. The locks are released on process exit.

## Registration and installation

| Platform | Mechanism | Registration |
| --- | --- | --- |
| [Linux](LINUX.md) | Dolphin service menu, Nautilus Scripts, Nemo actions, Thunar Send To and Caja Scripts | User data directories for four managers, `~/.config/caja/scripts` for Caja. DEB and RPM packages own the system files. Enable commands per account and remove them before removing the package. Live file-manager directories stay in place. The per-user archive registers and removes its own commands. |
| [Windows](../packaging/windows/README.md) | Classic Explorer verbs per supported extension | `HKCU\Software\Classes\SystemFileAssociations`. Windows 11 can show these under **Show more options**. Registration verifies a read-back receipt. Up to 15 files with the Document selection model, subject to shell policy. |
| [macOS](../packaging/macos/README.md) | Two localized Finder Quick Actions | Automator bundles in `~/Library/Services`. Use the installed app and confirm the actions in Finder settings. |

File associations and menu entries are separate. On Linux, packages register the MIME type. Opening a UDF requires a UDF-specific association to avoid launching a ZIP utility for the document container. Commands use an extension list derived from the registry. Input bytes must pass format detection. A name with a space, Unicode, percent sign or leading dash is passed as one argument. Platform-specific restrictions on the program path are documented in the platform guides. Work in a trusted local folder. A mapped drive can refer to a remote server.

## Native checks

Use a fresh account and synthetic data for each OS and CPU. Record version, architecture, packaging feature set, installer checksum and actual session type.

1. Install without changing the configured UDF handler. Confirm both menu titles in Turkish, then reinstall the commands in English. Close Udfora.
2. Select one document, then several files with spaces and non-ASCII names. Try a leading dash, a literal percent sequence, an existing UDF and an unreadable input. Check each outcome and the hashes of originals. Verify the contents of successful conversions separately.
3. Try conversion and opening with no association, with an unsuitable ZIP association and with a real UDF viewer in a disposable profile. Check the viewer title, page count and text. A failure to open must leave the saved document untouched.
4. Cancel a long batch. Check for stray document processes, profiles or files. Update the install, verify no duplicate commands, then remove it. Compare user registrations, unrelated files and default handlers with the baseline. Do not remove personal settings as part of this test.
5. On Linux test both X11 and Wayland. On Windows check the conventional menu on Windows 10 and 11. The modern top-level Explorer command is outstanding. On macOS check both processor families, application relocation, access prompts and Gatekeeper with the correct signing policy.

The [Phase 05 report](PHASE-05.md) and [earlier measurements](PHASE-04.md) separate source checks, emulation, native use and observed UYAP behavior. Workflow definitions and descriptor tests alone cannot establish shell behavior.
