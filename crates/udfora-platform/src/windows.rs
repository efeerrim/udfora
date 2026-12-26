use std::path::PathBuf;

use udfora_core::Locale;

use crate::escape::{reg_string, reject_control_characters};
use crate::formats::all_extensions;
use crate::install::MenuFile;
use crate::{ContextMenuAction, PathProblem, PlatformError, Result};

const HEADER: &str = "Windows Registry Editor Version 5.00\r\n\r\n";
const CLASSES: &str = "HKEY_CURRENT_USER\\Software\\Classes\\SystemFileAssociations";

pub(crate) const INSTALL_FILE: &str = "udfora-menu-install.reg";
const UNINSTALL_FILE: &str = "udfora-menu-uninstall.reg";

fn key(extension: &str, action: ContextMenuAction) -> String {
    let verb = match action {
        ContextMenuAction::ConvertToUdf => "UdforaConvert",
        ContextMenuAction::ConvertToUdfAndOpen => "UdforaConvertOpen",
    };
    format!("{CLASSES}\\.{extension}\\shell\\{verb}")
}

/// Per-user Explorer menu entries as `(install, uninstall)` `.reg` texts.
///
/// They appear under "Show more options" on Windows 11; the first-level menu there needs a signed
/// MSIX package with an `IExplorerCommand` handler, which Udfora does not ship.
pub fn generate_windows_classic_reg(
    udfora_cli_exe: &str,
    locale: Locale,
) -> Result<(String, String)> {
    reject_control_characters(udfora_cli_exe)?;
    // Windows file names cannot contain a double quote. A trailing backslash would escape the
    // closing quote of the command line, and Explorer expands %1-like sequences without offering
    // an escape for them.
    if udfora_cli_exe.contains(['"', '%']) || udfora_cli_exe.ends_with('\\') {
        return Err(PlatformError::InvalidProgramPath(
            PathProblem::WindowsCharacter,
        ));
    }

    let mut install = String::from(HEADER);
    for extension in all_extensions() {
        for action in ContextMenuAction::ALL {
            let key = key(extension, action);
            let command = format!(
                "\"{udfora_cli_exe}\" {} \"%1\"",
                action.cli_arguments(locale)
            );
            install.push_str(&format!(
                "[{key}]\r\n\
                 @=\"{label}\"\r\n\
                 \"UdforaOwner\"=\"io.github.udfora.menu.v1\"\r\n\
                 \"MultiSelectModel\"=\"Document\"\r\n\r\n\
                 [{key}\\command]\r\n\
                 @=\"{command}\"\r\n\r\n",
                label = reg_string(action.label(locale)),
                command = reg_string(&command),
            ));
        }
    }
    Ok((install, uninstall_reg()))
}

/// Does not depend on where the program is or was installed.
fn uninstall_reg() -> String {
    let mut uninstall = String::from(HEADER);
    for extension in all_extensions() {
        for action in ContextMenuAction::ALL {
            uninstall.push_str(&format!("[-{}]\r\n", key(extension, action)));
        }
    }
    uninstall
}

/// Encodes a `.reg` text as UTF-16LE with BOM, the encoding in which Registry Editor keeps
/// Turkish letters intact.
pub fn encode_reg_utf16le_bom(content: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 + content.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in content.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// For offline inspection by packagers. The installer uses the guarded HKCU routine below.
pub(crate) fn menu_files(udfora_cli_exe: &str, locale: Locale) -> Result<Vec<MenuFile>> {
    let (install, _) = generate_windows_classic_reg(udfora_cli_exe, locale)?;
    Ok(vec![
        MenuFile::new(INSTALL_FILE, encode_reg_utf16le_bom(&install), false),
        uninstall_file(),
    ])
}

pub(crate) fn uninstall_file() -> MenuFile {
    MenuFile::new(
        UNINSTALL_FILE,
        encode_reg_utf16le_bom(&uninstall_reg()),
        false,
    )
}

pub(crate) fn known_paths() -> Vec<PathBuf> {
    vec![PathBuf::from(INSTALL_FILE), PathBuf::from(UNINSTALL_FILE)]
}

pub(crate) fn owns_export(bytes: &[u8]) -> bool {
    let Some(utf16) = bytes.strip_prefix(&[0xff, 0xfe]) else {
        return false;
    };
    let (pairs, rest) = utf16.as_chunks::<2>();
    let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
    let Ok(reg) = String::from_utf16(&units) else {
        return false;
    };
    let Some(contents) = reg.strip_prefix(HEADER) else {
        return false;
    };
    let mut keys = 0;
    let mut commands = 0;
    let mut enabled = all_extensions();
    enabled.extend(["heic", "heif"]);
    for line in contents.lines().filter(|l| !l.is_empty()) {
        if matches!(
            line,
            r#""MultiSelectModel"="Document""# | r#""UdforaOwner"="io.github.udfora.menu.v1""#
        ) {
            continue;
        }
        if let Some(value) = line.strip_prefix("@=\"").and_then(|s| s.strip_suffix('"')) {
            // A user-added value or command turns this into a private file, even if it
            // still contains every one of our original registry keys.
            if ![Locale::Tr, Locale::En].iter().any(|locale| {
                ContextMenuAction::ALL.into_iter().any(|action| {
                    value == action.label(*locale)
                        || (value.starts_with("\\\"")
                            && value.ends_with(&format!(
                                "\\\" {} \\\"%1\\\"",
                                action.cli_arguments(*locale)
                            )))
                })
            }) {
                return false;
            }
            continue;
        }
        let Some(key) = line
            .strip_prefix("[-")
            .or_else(|| line.strip_prefix('['))
            .and_then(|s| s.strip_suffix(']'))
            .and_then(|s| s.strip_prefix(CLASSES))
            .and_then(|s| s.strip_prefix("\\."))
        else {
            return false;
        };
        let key = if let Some(verb) = key.strip_suffix("\\command") {
            commands += 1;
            verb
        } else {
            key
        };
        let Some((extension, verb)) = key.split_once("\\shell\\") else {
            return false;
        };
        if !enabled.contains(&extension) || !matches!(verb, "UdforaConvert" | "UdforaConvertOpen") {
            return false;
        }
        keys += 1;
    }
    rest.is_empty() && keys > 0 && (commands > 0 || contents.lines().all(|l| l.starts_with("[-")))
}

/// Run a fixed registry operation. All generated strings travel as Unicode environment
/// values to avoid putting executable paths into PowerShell source or into temporary scripts.
pub(crate) fn apply_registry(program: Option<&str>, locale: Locale) -> Result<bool> {
    if !cfg!(windows) {
        return Err(PlatformError::UnsupportedSystem);
    }
    let system = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .ok_or(PlatformError::UnsupportedSystem)?;
    let mut command =
        std::process::Command::new(system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let enabled = all_extensions().join(" ");
    command
        .args([
            "-NonInteractive",
            "-NoProfile",
            "-Command",
            concat!(
                include_str!("../../../packaging/windows/registry.ps1"),
                "\n$result = Set-UdforaExplorerMenu ([Microsoft.Win32.Registry]::CurrentUser)\n",
                "'udfora.menu.v1.' + $result",
            ),
        ])
        .env("UDFORA_MENU_EXE", program.unwrap_or_default())
        .env("UDFORA_MENU_EXT", enabled);
    for (name, action) in ["CONVERT", "OPEN"].into_iter().zip(ContextMenuAction::ALL) {
        command
            .env(format!("UDFORA_MENU_{name}_TITLE"), action.label(locale))
            .env(
                format!("UDFORA_MENU_{name}_ARGS"),
                action.cli_arguments(locale),
            );
    }
    let result = crate::notify::desktop_call(command, std::time::Duration::from_secs(30), None);
    registry_response(result.as_deref(), program.is_none(), locale)
}

fn registry_response(reply: Option<&str>, uninstalling: bool, locale: Locale) -> Result<bool> {
    // A PowerShell stub may exit successfully without executing a single instruction.
    match reply {
        Some("udfora.menu.v1.0") => Ok(true),
        Some("udfora.menu.v1.10") if uninstalling => Ok(false),
        Some("udfora.menu.v1.20") => Err(PlatformError::ForeignFile(
            "UdforaConvert / UdforaConvertOpen".into(),
        )),
        _ => Err(PlatformError::Io(std::io::Error::other(match locale {
            Locale::Tr => {
                "Dosya Gezgini menüsü doğrulanamadı. Windows PowerShell erişimini kontrol edin."
            }
            Locale::En => "Could not verify Explorer commands. Check access to Windows PowerShell.",
        }))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_requires_readback_confirmation_even_if_the_helper_exits_successfully() {
        for reply in [None, Some(""), Some("0"), Some("udfora.menu.v1.30")] {
            assert!(registry_response(reply, false, Locale::En).is_err());
            assert!(registry_response(reply, true, Locale::Tr).is_err());
        }
        let empty = Some("udfora.menu.v1.10");
        assert!(registry_response(empty, false, Locale::Tr).is_err());
        assert!(!registry_response(empty, true, Locale::En).unwrap());
        assert!(registry_response(Some("udfora.menu.v1.0"), false, Locale::Tr).unwrap());
    }
}
