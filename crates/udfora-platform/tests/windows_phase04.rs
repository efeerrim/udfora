//! Windows artifacts are data on non-Windows hosts. No registry is changed in these tests.
use udfora_core::Locale;
use udfora_platform::{
    ContextMenuAction, MenuSystem, PlatformError, all_extensions, generate_windows_classic_reg,
    write_menu_files,
};

#[test]
fn classic_verbs_use_only_hkcu_and_never_clear_a_key_before_an_update() {
    let exe = format!(
        r"C:\Users\Çağrı\{}\Udfora #1\udfora.exe",
        "uzun klasör\\".repeat(32)
    );
    for locale in [Locale::Tr, Locale::En] {
        let (install, uninstall) = generate_windows_classic_reg(&exe, locale).unwrap();
        assert!(!install.contains("[-"));
        assert!(!install.contains("cmd.exe"));
        assert!(!install.contains("powershell"));
        assert!(!install.contains("HKEY_LOCAL_MACHINE"));
        assert_eq!(
            install.matches("\"MultiSelectModel\"=\"Document\"").count(),
            all_extensions().len() * 2
        );
        for action in ContextMenuAction::ALL {
            assert_eq!(
                install.matches(action.label(locale)).count(),
                if action == ContextMenuAction::ConvertToUdf {
                    all_extensions().len() * 2
                } else {
                    all_extensions().len()
                }
            );
        }
        let entries = install
            .lines()
            .filter(|line| line.contains(" convert "))
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 2 * all_extensions().len());
        for command in entries {
            assert!(command.contains(r"Çağrı"));
            assert!(command.contains(" convert --mode auto --lang "));
            assert!(command.ends_with(r#" --notify -- \"%1\"""#));
        }
        assert!(!install.contains(r"\.udf\shell"));
        assert!(
            uninstall
                .lines()
                .filter(|l| l.starts_with("[-"))
                .all(|line| line
                    .starts_with(r"[-HKEY_CURRENT_USER\Software\Classes\SystemFileAssociations\."))
        );
    }
}

#[test]
fn an_unrelated_utf16_file_with_the_word_udfora_is_never_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let files = MenuSystem::Windows
        .menu_files(r"C:\Program Files\Udfora\udfora.exe", Locale::Tr)
        .unwrap();
    let path = dir.path().join(&files[0].relative_path);
    let note = udfora_platform::encode_reg_utf16le_bom("I use Udfora");
    std::fs::write(&path, &note).unwrap();
    assert!(matches!(
        write_menu_files(dir.path(), &files),
        Err(PlatformError::ForeignFile(_))
    ));
    assert_eq!(std::fs::read(path).unwrap(), note);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn an_edited_registry_export_is_preserved_instead_of_being_cleaned_up() {
    let dir = tempfile::tempdir().unwrap();
    let files = MenuSystem::Windows
        .menu_files(r"C:\Program Files\Udfora\udfora.exe", Locale::En)
        .unwrap();
    write_menu_files(dir.path(), &files).unwrap();
    write_menu_files(dir.path(), &files).unwrap();
    let path = dir.path().join(&files[0].relative_path);
    let mut changed = std::fs::read(&path).unwrap();
    changed.extend_from_slice(
        &udfora_platform::encode_reg_utf16le_bom("\"OtherName\"=\"user value\"\r\n")[2..],
    );
    std::fs::write(&path, &changed).unwrap();
    assert!(matches!(
        write_menu_files(dir.path(), &files),
        Err(PlatformError::ForeignFile(_))
    ));
    assert_eq!(std::fs::read(&path).unwrap(), changed);
}
