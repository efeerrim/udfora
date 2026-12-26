//! Work under an explicit temporary Services root. No Finder or user preferences needed.
use std::fs;

use udfora_core::Locale;
use udfora_platform::{
    ContextMenuAction, MenuSystem, PlatformError, generate_quick_action, install_menu,
    uninstall_menu,
};

#[test]
fn finder_bundle_cleanup_keeps_unrelated_files_inside_the_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let path = "/Users/Örnek/O'Hara & %/Udfora.app/Contents/MacOS/udfora";
    install_menu(MenuSystem::MacOs, dir.path(), path, Locale::En).unwrap();
    let local_note = dir.path().join("Convert to UDF.workflow/Contents/own.txt");
    fs::write(&local_note, b"private note").unwrap();
    install_menu(MenuSystem::MacOs, dir.path(), path, Locale::Tr).unwrap();
    assert_eq!(fs::read(&local_note).unwrap(), b"private note");
    uninstall_menu(MenuSystem::MacOs, dir.path()).unwrap();
    assert_eq!(fs::read(&local_note).unwrap(), b"private note");
}

#[test]
fn macos_foreign_workflow_cannot_be_claimed_by_a_product_name() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir
        .path()
        .join("Convert to UDF.workflow/Contents/Info.plist");
    let other = br#"<?xml version="1.0"?><plist><string>Udfora documents</string></plist>"#;
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, other).unwrap();
    assert!(matches!(
        install_menu(MenuSystem::MacOs, dir.path(), "/opt/udfora", Locale::En),
        Err(PlatformError::ForeignFile(_))
    ));
    let report = uninstall_menu(MenuSystem::MacOs, dir.path()).unwrap();
    assert!(report.kept.contains(&file));
    assert_eq!(fs::read(file).unwrap(), other);
}

#[test]
fn finder_does_not_replace_a_customized_automator_action_with_udfora_identifiers() {
    let dir = tempfile::tempdir().unwrap();
    let binary = "/Users/Örnek/O'Hara & %/Udfora.app/Contents/MacOS/udfora";
    install_menu(MenuSystem::MacOs, dir.path(), binary, Locale::En).unwrap();
    let workflow = dir
        .path()
        .join("Convert to UDF.workflow/Contents/document.wflow");
    let edited = fs::read_to_string(&workflow)
        .unwrap()
        .replace("exec ", "echo custom\nexec ");
    fs::write(&workflow, &edited).unwrap();
    assert!(matches!(
        install_menu(MenuSystem::MacOs, dir.path(), binary, Locale::En),
        Err(PlatformError::ForeignFile(_))
    ));
    let report = uninstall_menu(MenuSystem::MacOs, dir.path()).unwrap();
    assert!(report.kept.contains(&workflow));
    assert_eq!(fs::read_to_string(workflow).unwrap(), edited);
}

#[test]
fn finder_entries_are_bilingual_and_select_files_as_arguments() {
    for locale in [Locale::En, Locale::Tr] {
        for action in ContextMenuAction::ALL {
            let (info, workflow) = generate_quick_action(
                "/Applications/Udfora.app/Contents/MacOS/udfora",
                action,
                locale,
            )
            .unwrap();
            assert!(info.contains(action.label(locale)));
            assert!(info.contains("com.apple.finder"));
            assert!(info.contains("com.adobe.pdf"));
            assert_eq!(info.contains("public.heic"), cfg!(feature = "heic"));
            assert!(workflow.contains("<key>inputMethod</key>\n\t\t\t\t\t<integer>1</integer>"));
            assert!(workflow.contains(" --notify -- &quot;$@&quot;"));
            assert!(workflow.contains(&format!("convert --mode auto --lang {}", locale.code())));
            assert_eq!(
                workflow.contains(" --open "),
                action == ContextMenuAction::ConvertToUdfAndOpen
            );
            assert!(!workflow.contains("eval "));
        }
    }
}
