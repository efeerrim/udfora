//! Only explicit desktop preferences may cross a session boundary.

use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use udfora_core::{Locale, OverwritePolicy, io_safe::read_file_bounded, write_atomic};

use crate::text::ModeChoice;
use crate::theme::ThemePreference;

pub const DPI_CHOICES: [u16; 3] = [150, 200, 300];
pub const MAX_ACTIVE: usize = 2;
const MAX_CONFIG_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub locale: Locale,
    pub theme: ThemePreference,
    pub default_mode: ModeChoice,
    pub dpi: u16,
    pub parallelism: usize,
    pub output_folder: Option<PathBuf>,
    pub number_copies: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            locale: Locale::default(),
            theme: ThemePreference::System,
            default_mode: ModeChoice::Automatic,
            dpi: DPI_CHOICES[0],
            parallelism: MAX_ACTIVE,
            output_folder: None,
            number_copies: false,
        }
    }
}

impl Preferences {
    fn valid(&self) -> bool {
        DPI_CHOICES.contains(&self.dpi)
            && (1..=MAX_ACTIVE).contains(&self.parallelism)
            && self.output_folder.as_deref().is_none_or(allowed_folder)
    }
}

/// Check the path syntax before doing I/O. A stored UNC or device path must not
/// trigger a remote lookup when the user next converts an unrelated document.
/// A mapped or mounted drive still depends on the operating system.
pub fn allowed_folder(path: &Path) -> bool {
    if !path.is_absolute()
        || path.components().any(|part| part == Component::ParentDir)
        || !path
            .to_str()
            .is_some_and(|s| !s.chars().any(crate::text::unsafe_for_display))
    {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    {
        !path.as_os_str().as_encoded_bytes().starts_with(b"//")
    }
}

#[derive(Clone)]
pub struct Store(Option<PathBuf>);

impl Store {
    pub fn for_user() -> Self {
        let absolute = |name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| allowed_folder(p))
        };
        #[cfg(windows)]
        let folder = absolute("LOCALAPPDATA").map(|p| p.join("Udfora"));
        #[cfg(target_os = "macos")]
        let folder = absolute("HOME").map(|p| p.join("Library/Application Support/Udfora"));
        #[cfg(not(any(windows, target_os = "macos")))]
        let folder = absolute("XDG_CONFIG_HOME")
            .or_else(|| absolute("HOME").map(|p| p.join(".config")))
            .map(|p| p.join("udfora"));
        Self(folder)
    }

    #[cfg(test)]
    pub fn under(folder: &Path) -> Self {
        Self(Some(folder.join("udfora")))
    }

    /// Do not follow a link at the application directory or settings file. Missing files
    /// mean a fresh profile. Invalid data must be reported before a new preference is saved.
    fn file(&self) -> Result<PathBuf, ()> {
        let folder = self.0.as_ref().ok_or(())?;
        if let Some(meta) = metadata(folder)?
            && !meta.is_dir()
        {
            return Err(());
        }
        let file = folder.join("settings.json");
        if let Some(meta) = metadata(&file)?
            && !meta.is_file()
        {
            return Err(());
        }
        Ok(file)
    }

    pub fn load(&self) -> Result<Preferences, ()> {
        let path = self.file()?;
        if metadata(&path)?.is_none() {
            return Ok(Preferences::default());
        }
        let bytes = read_file_bounded(&path, MAX_CONFIG_BYTES).map_err(|_| ())?;
        let prefs: Preferences = serde_json::from_slice(&bytes).map_err(|_| ())?;
        prefs.valid().then_some(prefs).ok_or(())
    }

    pub fn save(&self, prefs: &Preferences) -> Result<(), ()> {
        if !prefs.valid() {
            return Err(());
        }
        let path = self.file()?;
        let bytes = serde_json::to_vec(prefs).map_err(|_| ())?;
        if bytes.len() as u64 > MAX_CONFIG_BYTES {
            return Err(());
        }
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(path.parent().ok_or(())?).map_err(|_| ())?;
        write_atomic(&path, &bytes, OverwritePolicy::Allow, None).map_err(|_| ())
    }
}

fn metadata(path: &Path) -> Result<Option<std::fs::Metadata>, ()> {
    match path.symlink_metadata() {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_round_trip_only_the_deliberately_chosen_settings() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::under(dir.path());
        let mut prefs = store.load().unwrap();
        assert_eq!(prefs.default_mode, ModeChoice::Automatic);
        assert!(prefs.output_folder.is_none());
        assert!(!prefs.number_copies);
        assert!(!store.file().unwrap().exists());
        prefs.locale = Locale::En;
        prefs.theme = ThemePreference::Dark;
        prefs.default_mode = ModeChoice::Editable;
        prefs.dpi = 300;
        prefs.parallelism = 1;
        prefs.output_folder = Some(dir.path().join("Özel klasör"));
        prefs.number_copies = true;
        store.save(&prefs).unwrap();
        assert_eq!(store.load().unwrap(), prefs);
        let path = store.file().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 7);
        assert_eq!(json["default_mode"], "editable");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for entry in [path.as_path(), path.parent().unwrap()] {
                assert_eq!(entry.metadata().unwrap().permissions().mode() & 0o077, 0);
            }
        }
    }

    #[test]
    fn unreadable_or_unsafe_settings_are_never_applied_or_rewritten_at_startup() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::under(dir.path());
        store.save(&Preferences::default()).unwrap();
        let path = store.file().unwrap();
        for raw in [
            r#"{"output_folder":"relative"}"#,
            r#"{"output_folder":"//remote/share"}"#,
            r#"{"output_folder":"\\\\?\\UNC\\remote\\share"}"#,
            r#"{"output_folder":"\\\\.\\device\\hidden"}"#,
            r#"{"parallelism":0}"#,
            r#"{"parallelism":3}"#,
            r#"{"dpi":72}"#,
            r#"{"overwrite":true}"#,
            "invalid JSON",
        ] {
            std::fs::write(&path, raw).unwrap();
            assert!(store.load().is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        }
        std::fs::write(&path, vec![b' '; MAX_CONFIG_BYTES as usize + 1]).unwrap();
        assert!(store.load().is_err());
    }

    #[test]
    #[cfg(unix)]
    fn linked_settings_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::under(dir.path());
        let target = dir.path().join("original");
        std::fs::write(&target, "{}").unwrap();
        let file = store.file().unwrap();
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, file).unwrap();
        assert!(store.load().is_err());
        assert!(store.save(&Preferences::default()).is_err());
        assert_eq!(std::fs::read_to_string(target).unwrap(), "{}");
    }
}
