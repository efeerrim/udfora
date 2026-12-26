//! Context menu changes happen on demand and only for the current user.

use std::path::{Path, PathBuf};

use udfora_core::Locale;
use udfora_platform::{MenuSystem, PlatformError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuStatus {
    #[default]
    Idle,
    ConfirmRemoval,
    Working,
    Installed(Locale),
    Removed,
    ForeignFile,
    MissingCli,
    Unsupported,
    Failed,
}

impl MenuStatus {
    pub fn install(locale: Locale) -> Self {
        let Some(system) = MenuSystem::current() else {
            return Self::Unsupported;
        };
        let Some(cli) = std::env::current_exe()
            .ok()
            .and_then(|path| sibling_cli(&path))
        else {
            return Self::MissingCli;
        };
        let Some(program) = cli.to_str() else {
            return Self::MissingCli;
        };
        match system.install_user(program, locale) {
            Ok(_) => Self::Installed(locale),
            Err(error) => Self::from(error),
        }
    }

    pub fn remove() -> Self {
        let Some(system) = MenuSystem::current() else {
            return Self::Unsupported;
        };
        match system.uninstall_user() {
            Ok(report) if report.kept.is_empty() => Self::Removed,
            Ok(_) => Self::ForeignFile,
            Err(error) => Self::from(error),
        }
    }
}

impl From<PlatformError> for MenuStatus {
    fn from(error: PlatformError) -> Self {
        match error {
            PlatformError::ForeignFile(_) => Self::ForeignFile,
            PlatformError::UnsupportedSystem => Self::Unsupported,
            PlatformError::InvalidProgramPath(_) => Self::MissingCli,
            _ => Self::Failed,
        }
    }
}

/// Never pick up a program from PATH, the working directory or a user document.
fn sibling_cli(desktop: &Path) -> Option<PathBuf> {
    if !desktop.is_absolute() {
        return None;
    }
    #[cfg(unix)]
    let desktop = desktop.canonicalize().ok()?;
    let cli = desktop.with_file_name(format!("udfora{}", std::env::consts::EXE_SUFFIX));
    let meta = cli.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let parent = desktop.parent()?.metadata().ok()?;
        if meta.mode() & 0o111 == 0
            || meta.mode() & 0o022 != 0
            || parent.mode() & 0o022 != 0
            || meta.uid() != desktop.metadata().ok()?.uid()
            || ![0, meta.uid()].contains(&parent.uid())
        {
            return None;
        }
    }
    Some(cli)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn context_menu_requires_a_private_install_with_an_executable_sibling() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let app = root.join("udfora-desktop");
        let cli = root.join("udfora");
        std::fs::write(&app, "test").unwrap();
        assert!(sibling_cli(&app).is_none());
        symlink(&app, &cli).unwrap();
        assert!(sibling_cli(&app).is_none());
        std::fs::remove_file(&cli).unwrap();
        std::fs::write(&cli, "test").unwrap();
        let permission = |path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        permission(&root, 0o700);
        permission(&cli, 0o600);
        assert!(sibling_cli(&app).is_none());
        permission(&cli, 0o755);
        assert_eq!(sibling_cli(&app), Some(cli.clone()));
        permission(&cli, 0o777);
        assert!(sibling_cli(&app).is_none());
        assert!(sibling_cli(Path::new("udfora-desktop")).is_none());
    }
}
