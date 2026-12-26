// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop integration must leave existing file-manager preferences and other scripts alone.
use std::fs;

use udfora_core::Locale;
use udfora_platform::{
    ContextMenuAction, MenuSystem, PlatformError, install_menu, uninstall_menu, write_menu_files,
};

#[test]
fn thunar_sendto_and_caja_scripts_keep_the_complete_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let uca = root.join("Thunar/uca.xml");
    fs::create_dir(uca.parent().unwrap()).unwrap();
    fs::write(&uca, "<actions><!-- custom --></actions>").unwrap();
    let paths = install_menu(MenuSystem::Linux, root, "/opt/özel %F/udfora", Locale::Tr).unwrap();
    assert_eq!(paths.len(), 9);
    for action in ContextMenuAction::ALL {
        let open = action == ContextMenuAction::ConvertToUdfAndOpen;
        let script = root.join("caja/scripts").join(action.label(Locale::Tr));
        let content = fs::read_to_string(&script).unwrap();
        assert!(content.contains("'/opt/özel %F/udfora' convert --mode auto --lang tr"));
        assert_eq!(content.contains(" --open "), open);
        assert!(content.ends_with(" --notify -- \"$@\"\n"));

        let entry = if open {
            "udfora-convert-open.desktop"
        } else {
            "udfora-convert.desktop"
        };
        let content = fs::read_to_string(root.join("Thunar/sendto").join(entry)).unwrap();
        assert!(content.contains("Type=Application\n"));
        assert!(content.contains("MimeType=") && content.contains("application/pdf;"));
        assert!(content.contains(&format!("Name[tr]={}\n", action.label(Locale::Tr))));
        assert!(content.contains(&format!("Name={}\n", action.label(Locale::En))));
        let exec = content
            .lines()
            .find(|line| line.starts_with("Exec="))
            .unwrap();
        assert!(exec.starts_with(
            "Exec=/usr/bin/env -C \"/opt/özel %%F\" \"./udfora\" convert --mode auto --lang tr"
        ));
        assert_eq!(exec.contains(" --open "), open);
        assert!(exec.ends_with(" --notify -- %F"));
    }
    assert_eq!(
        uninstall_menu(MenuSystem::Linux, root)
            .unwrap()
            .removed
            .len(),
        9
    );
    assert_eq!(
        fs::read_to_string(uca).unwrap(),
        "<actions><!-- custom --></actions>"
    );
}

#[test]
fn a_foreign_script_mentioning_udfora_is_neither_replaced_nor_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let other = root.join("nautilus/scripts/Convert to UDF");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    let contents = "#!/bin/sh\n# My workflow uses Udfora\nexec /opt/local/workflow \"$@\"\n";
    fs::write(&other, contents).unwrap();
    assert!(matches!(
        install_menu(MenuSystem::Linux, root, "/usr/bin/udfora", Locale::En),
        Err(PlatformError::ForeignFile(_))
    ));
    assert_eq!(
        uninstall_menu(MenuSystem::Linux, root).unwrap().kept,
        std::slice::from_ref(&other)
    );
    assert_eq!(fs::read_to_string(other).unwrap(), contents);
}

#[cfg(unix)]
#[test]
fn menu_export_and_uninstall_stay_inside_the_requested_directory() {
    use udfora_platform::MenuFile;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("export");
    fs::create_dir(&root).unwrap();
    let other = temp.path().join("foreign");
    fs::create_dir_all(other.join("scripts")).unwrap();
    let script = other.join("scripts/Convert to UDF");
    let contents = "#!/bin/sh\n# Installed by \"udfora menu install\".\nexec false\n";
    fs::write(&script, contents).unwrap();
    std::os::unix::fs::symlink(&other, root.join("nautilus")).unwrap();
    assert!(install_menu(MenuSystem::Linux, &root, "/usr/bin/udfora", Locale::En).is_err());
    uninstall_menu(MenuSystem::Linux, &root).unwrap();
    assert_eq!(fs::read_to_string(&script).unwrap(), contents);
    for path in [
        "../outside",
        temp.path().join("absolute").to_str().unwrap(),
        "sub/../../outside",
    ] {
        let file = MenuFile {
            relative_path: path.into(),
            contents: b"test".to_vec(),
            executable: false,
        };
        assert!(write_menu_files(&root, &[file]).is_err());
    }
    assert!(!temp.path().join("outside").exists());
}

#[test]
fn conflicting_actions_abort_before_the_first_write() {
    let temp = tempfile::tempdir().unwrap();
    let mut files = MenuSystem::Linux
        .menu_files("/usr/bin/udfora", Locale::Tr)
        .unwrap();
    let mut duplicate = files[0].clone();
    duplicate.contents = b"would overwrite an earlier item".to_vec();
    files.push(duplicate);
    assert!(write_menu_files(temp.path(), &files).is_err());
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn script_managers_keep_percent_codes_literal_and_refuse_ambiguous_line_breaks() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("Udfora 'portable'");
    fs::write(&program, "#!/bin/sh\nprintf '%s\\0' \"$@\"\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    install_menu(
        MenuSystem::Linux,
        dir.path(),
        program.to_str().unwrap(),
        Locale::En,
    )
    .unwrap();
    for manager in ["nautilus", "caja"] {
        let script = dir.path().join(manager).join("scripts/Convert to UDF");
        let run = |paths: &str, uris: &str| {
            let prefix = manager.to_uppercase();
            Command::new(&script)
                .env_clear()
                .arg("-alıntı \"2\".txt")
                .arg("İş 1  #ters.txt")
                .env("PATH", dir.path())
                .env(format!("{prefix}_SCRIPT_SELECTED_FILE_PATHS"), paths)
                .env(format!("{prefix}_SCRIPT_SELECTED_URIS"), uris)
                .output()
                .unwrap()
        };
        let output = run(
            "/dosya/-alıntı \"2\".txt\n/dosya/İş 1 %F #ters.txt\n",
            "file:///dosya/example1\nfile:///dosya/example2\n",
        );
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            stdout.ends_with("--\0/dosya/-alıntı \"2\".txt\0/dosya/İş 1 %F #ters.txt\0"),
            "{stdout}"
        );
        let ambiguous = run(
            "/dosya/first\n/dosya/second\n",
            "file:///dosya/first%0A/dosya/second\n",
        );
        assert!(!ambiguous.status.success());
        assert!(ambiguous.stdout.is_empty());
    }
}
