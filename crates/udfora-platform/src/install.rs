//! Writes and removes the menu files. Only files Udfora created are ever replaced or deleted.

use std::path::{Path, PathBuf};

use udfora_core::{Locale, OverwritePolicy, write_atomic};

use crate::{PlatformError, Result, linux, macos, windows};

/// One file of a menu integration, relative to the root of its [`MenuSystem`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuFile {
    pub relative_path: PathBuf,
    pub contents: Vec<u8>,
    pub executable: bool,
}

impl MenuFile {
    pub(crate) fn new(
        relative_path: impl Into<PathBuf>,
        contents: impl Into<Vec<u8>>,
        executable: bool,
    ) -> Self {
        Self {
            relative_path: relative_path.into(),
            contents: contents.into(),
            executable,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RemovedMenu {
    pub removed: Vec<PathBuf>,
    /// Same name as one of our files, but not created by Udfora, so it was left in place.
    pub kept: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuSystem {
    Linux,
    MacOs,
    Windows,
}

impl MenuSystem {
    pub fn current() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else if cfg!(windows) {
            Some(Self::Windows)
        } else if cfg!(unix) {
            Some(Self::Linux)
        } else {
            None
        }
    }

    /// Per-user folder the menu files belong in; administrator rights are never needed.
    pub fn user_root(self) -> Result<PathBuf> {
        let variable = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let root = match self {
            Self::Linux => variable("XDG_DATA_HOME")
                .or_else(|| variable("HOME").map(|home| home.join(".local/share"))),
            Self::MacOs => variable("HOME").map(|home| home.join("Library/Services")),
            Self::Windows => variable("LOCALAPPDATA").map(|base| base.join("Udfora")),
        };
        root.ok_or(PlatformError::UnsupportedSystem)
    }

    pub fn menu_files(self, udfora_cli_bin: &str, locale: Locale) -> Result<Vec<MenuFile>> {
        match self {
            Self::Linux => linux::menu_files(udfora_cli_bin, locale),
            Self::MacOs => macos::menu_files(udfora_cli_bin, locale),
            Self::Windows => windows::menu_files(udfora_cli_bin, locale),
        }
    }

    /// Install in the current user's file manager directories. Caja uses XDG_CONFIG_HOME.
    pub fn install_user(self, program: &str, locale: Locale) -> Result<Vec<PathBuf>> {
        let root = self.user_root()?;
        if self == Self::Linux {
            install_linux(&root, &linux::config_root()?, program, locale)
        } else {
            install_menu(self, &root, program, locale)
        }
    }

    pub fn uninstall_user(self) -> Result<RemovedMenu> {
        let root = self.user_root()?;
        if self == Self::Linux {
            remove_known_files(self, &root, &linux::config_root()?, &[])
        } else {
            uninstall_menu(self, &root)
        }
    }

    /// `(path to delete, file whose contents prove it is ours)`.
    fn known_paths(self) -> Vec<(PathBuf, PathBuf)> {
        let files = match self {
            Self::MacOs => return macos::known_bundles(),
            Self::Linux => linux::known_paths(),
            Self::Windows => windows::known_paths(),
        };
        files.into_iter().map(|p| (p.clone(), p)).collect()
    }
}

/// Install under an explicit root. Use [MenuSystem::install_user] for native XDG paths.
pub fn install_menu(
    system: MenuSystem,
    root: &Path,
    udfora_cli_bin: &str,
    locale: Locale,
) -> Result<Vec<PathBuf>> {
    if system == MenuSystem::Linux {
        return install_linux(root, root, udfora_cli_bin, locale);
    }
    let files = system.menu_files(udfora_cli_bin, locale)?;
    if system == MenuSystem::Windows {
        windows::apply_registry(Some(udfora_cli_bin), locale)?;
        remove_known_files(system, root, root, &[])?;
        return Ok(vec![registry_location()]);
    }
    let written = write_menu_files(root, &files)?;
    remove_known_files(system, root, root, &written)?;
    Ok(written)
}

fn install_linux(
    data: &Path,
    config: &Path,
    program: &str,
    locale: Locale,
) -> Result<Vec<PathBuf>> {
    // Check both locations before changing either. Keep the previous language's
    // scripts until every replacement has been written.
    let files = linux::menu_files(program, locale)?;
    let written = write_checked(files.iter().map(|file| {
        let root = if linux::in_config_root(&file.relative_path) {
            config
        } else {
            data
        };
        (root, file)
    }))?;
    remove_known_files(MenuSystem::Linux, data, config, &written)?;
    Ok(written)
}

/// Removes everything [`install_menu`] may have created, in any language.
pub fn uninstall_menu(system: MenuSystem, root: &Path) -> Result<RemovedMenu> {
    let registry_changed =
        system == MenuSystem::Windows && windows::apply_registry(None, Locale::En)?;
    let mut report = remove_known_files(system, root, root, &[])?;
    if registry_changed {
        report.removed.push(registry_location());
    }
    // Only the explicit export tree is ours to prune on Linux.
    if system == MenuSystem::Linux {
        for path in &report.removed {
            remove_empty_parents(root, path);
        }
    }
    if system == MenuSystem::Windows {
        let _ = std::fs::remove_dir(root);
    }
    Ok(report)
}

/// Writes the files below `root` without touching anything else there.
pub fn write_menu_files(root: &Path, files: &[MenuFile]) -> Result<Vec<PathBuf>> {
    write_checked(files.iter().map(|file| (root, file)))
}

fn write_checked<'a>(
    entries: impl Iterator<Item = (&'a Path, &'a MenuFile)>,
) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let mut plan = Vec::new();
    for (root, file) in entries {
        let path = root.join(&file.relative_path);
        let conflict = || PlatformError::ForeignFile(file.relative_path.display().to_string());
        if !inside_root(root, &file.relative_path)? || paths.contains(&path) {
            return Err(conflict());
        }
        // A name that was free during preflight must stay no-clobber, even if a
        // concurrent installer creates a file between the check and the write.
        let overwrite = match path.symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => OverwritePolicy::Forbid,
            Err(error) => return Err(error.into()),
            Ok(_) if created_by_udfora(&path) => OverwritePolicy::Allow,
            Ok(_) => return Err(conflict()),
        };
        paths.push(path);
        plan.push((file, overwrite));
    }
    for (path, (file, overwrite)) in paths.iter().zip(plan) {
        write_atomic(path, &file.contents, overwrite, None)?;
        set_mode(path, file.executable)?;
    }
    Ok(paths)
}

/// Reject absolute paths, parent traversal and symlinks below the chosen root.
/// The XDG root itself may be a symlink explicitly configured by the user.
fn inside_root(root: &Path, relative: &Path) -> Result<bool> {
    let mut current = root.to_path_buf();
    for component in relative.components() {
        let std::path::Component::Normal(name) = component else {
            return Ok(false);
        };
        current.push(name);
        match current.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => return Ok(false),
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(!relative.as_os_str().is_empty())
}

fn remove_known_files(
    system: MenuSystem,
    data: &Path,
    config: &Path,
    preserve: &[PathBuf],
) -> Result<RemovedMenu> {
    let mut report = RemovedMenu::default();
    for (relative, proof) in system.known_paths() {
        let root = if system == MenuSystem::Linux && linux::in_config_root(&relative) {
            config
        } else {
            data
        };
        let path = root.join(&relative);
        if preserve.contains(&path) {
            continue;
        }
        if !inside_root(root, &proof)? {
            report.kept.push(path);
            continue;
        }
        let Ok(_) = path.symlink_metadata() else {
            continue;
        };
        if !created_by_udfora(&root.join(proof)) {
            report.kept.push(path);
            continue;
        }
        std::fs::remove_file(&path)?;
        // Live XDG directories belong to the file managers. Removing even
        // an empty one invalidates existing watches across a reinstall.
        if system != MenuSystem::Linux {
            remove_empty_parents(root, &path);
        }
        report.removed.push(path);
    }
    Ok(report)
}

/// `remove_dir` only succeeds on empty folders, so folders holding anything else survive.
fn remove_empty_parents(root: &Path, path: &Path) {
    let parents = path.ancestors().skip(1);
    for parent in parents.take_while(|p| *p != root && p.starts_with(root)) {
        if std::fs::remove_dir(parent).is_err() {
            break;
        }
    }
}

fn created_by_udfora(path: &Path) -> bool {
    use std::io::Read;

    const PROBE_BYTES: u64 = 256 * 1024;
    if !path
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() <= PROBE_BYTES)
    {
        return false;
    }
    let mut bytes = Vec::new();
    let read =
        std::fs::File::open(path).and_then(|file| file.take(PROBE_BYTES).read_to_end(&mut bytes));
    if read.is_err() {
        return false;
    }
    if let Ok(text) = std::str::from_utf8(&bytes) {
        let owned = text.starts_with("#!/bin/sh\n# Installed by \"udfora menu install\".\n")
            || (text.starts_with("[Desktop Entry]\n")
                && text
                    .lines()
                    .any(|line| matches!(line, "X-KDE-Submenu=Udfora" | "X-Udfora-Action=true")))
            || text.starts_with("[Nemo Action]\n")
                && text.contains(
                    "\nComment=Convert on this computer to the UYAP UDF format with Udfora\n",
                );
        if owned {
            return text.contains(" convert --mode auto --lang ") && text.contains(" --notify -- ");
        }
    }
    windows::owns_export(&bytes) || macos::owns_export(&bytes)
}

#[cfg(unix)]
fn set_mode(path: &Path, executable: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mode = if executable { 0o755 } else { 0o644 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _executable: bool) -> Result<()> {
    Ok(())
}

fn registry_location() -> PathBuf {
    PathBuf::from(r"HKCU\Software\Classes\SystemFileAssociations")
}
