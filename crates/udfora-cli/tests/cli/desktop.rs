//! Menus, notifications and opening results, with stand-ins for the desktop's own programs.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::support::*;

// The live folders belong to their file managers. Verify every entry, including
// hidden files, while allowing only the empty directories they are watching.
fn only_manager_directories(root: &Path, directories: &[&str]) {
    assert_eq!(std::fs::read_dir(root).unwrap().count(), directories.len());
    for dir in directories {
        let path = root.join(dir);
        assert!(path.symlink_metadata().unwrap().is_dir());
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
        assert_eq!(std::fs::read_dir(path).unwrap().count(), 0);
    }
}

const DATA_DIRS: &[&str] = &[
    "kio/servicemenus",
    "Thunar/sendto",
    "nautilus/scripts",
    "nemo/actions",
];

/// A `PATH` whose `xdg-open` and `notify-send` write their arguments to files.
fn fake_desktop(dir: &Path) -> (String, PathBuf, PathBuf) {
    let bin = dir.join("bin");
    let opened = dir.join("opened");
    let notified = dir.join("notified");
    let record = |log: &Path| format!("printf '%s\\n' \"$@\" >>'{}'", log.display());
    script(&bin.join("xdg-open"), &record(&opened));
    script(
        &bin.join("xdg-mime"),
        r#"case "$2" in filetype) echo application/udf ;; default) echo dokuman.desktop ;; esac"#,
    );
    script(&bin.join("notify-send"), &record(&notified));
    (format!("{}:/usr/bin:/bin", bin.display()), opened, notified)
}

fn wait_for(path: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if text.ends_with('\n') || Instant::now() > deadline {
            return text;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn open_starts_the_default_program_with_an_absolute_path_and_skips_incomplete_files() {
    let dir = tempfile::tempdir().unwrap();
    let (path, opened, _) = fake_desktop(dir.path());
    write(dir.path(), "-ek 100% #1.docx", &docx(1));
    write(dir.path(), "eksik.docx", &docx_with_missing_picture());
    let output = udfora()
        .args([
            "convert",
            "--open",
            "--mode",
            "editable",
            "--allow-degraded",
            "--lang",
            "tr",
            "--",
        ])
        .args(["-ek 100% #1.docx", "eksik.docx"])
        .current_dir(dir.path())
        .env("PATH", &path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(10), "{}", stderr(&output));
    assert!(stderr(&output).contains("eksik.udf: eksik içerik nedeniyle"));
    let expected = dir.path().join("-ek 100% #1.udf");
    assert_eq!(wait_for(&opened).trim_end(), expected.to_str().unwrap());
}

#[test]
fn association_checks_distinguish_a_failed_lookup_from_an_absent_viewer() {
    for (lang, unverified, missing) in [
        (
            "en",
            "could not be verified",
            "No UDF application is configured",
        ),
        ("tr", "doğrulanamadı", "UDF uygulaması bulunamadı"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (path, opened, notified) = fake_desktop(dir.path());
        script(
            &dir.path().join("bin/xdg-mime"),
            r#"case "$3" in
                */01*.udf) echo application/udf ;;
                */02*.udf) exit 1 ;;
                */03*.udf) echo application/x-uyap-udf ;;
                application/udf) echo dokuman.desktop ;;
                application/x-uyap-udf) exit 0 ;;
                *) exit 2 ;;
            esac"#,
        );
        let mut command = udfora();
        command.args([
            "convert", "--open", "--notify", "--json", "--lang", lang, "--",
        ]);
        for number in 1..=3 {
            command.arg(write(
                dir.path(),
                &format!("0{number} Ölçü & %F.txt"),
                b"77.7 mg/dL\n",
            ));
        }
        let output = command
            .current_dir(dir.path())
            .env("PATH", path)
            .output()
            .unwrap();
        let messages = stderr(&output);
        assert_eq!(output.status.code(), Some(10), "{messages}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["open_failed_count"], 2);
        assert_eq!(report["open_dispatched_count"], 1);
        assert_eq!(messages.matches(missing).count(), 1, "{messages}");
        assert_eq!(messages.matches(unverified).count(), 1, "{messages}");
        assert!(!messages.contains("Ölçü"));
        assert!(!wait_for(&notified).contains("Ölçü"));
        let first = dir.path().join("01 Ölçü & %F.udf");
        assert_eq!(wait_for(&opened).trim_end(), first.to_str().unwrap());
        for number in 1..=3 {
            assert!(
                dir.path()
                    .join(format!("0{number} Ölçü & %F.udf"))
                    .is_file()
            );
        }
    }
}

#[test]
fn association_checks_reject_a_saved_file_changed_during_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let (path, opened, notified) = fake_desktop(dir.path());
    script(
        &dir.path().join("bin/xdg-mime"),
        r#"case "$2" in
            filetype) echo application/udf ;;
            default) printf 'updated' >> 'version.udf'; echo dokuman.desktop ;;
        esac"#,
    );
    let source = write(dir.path(), "version.txt", b"72.8 mg/dL\n");
    let output = udfora()
        .args([
            "convert", "--open", "--notify", "--json", "--lang", "en", "--",
        ])
        .arg(&source)
        .env("PATH", path)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["open_dispatched_count"], 0);
    assert_eq!(report["open_changed_count"], 1);
    assert!(wait_for(&notified).contains("changed since conversion"));
    assert!(!opened.exists());
    assert_eq!(std::fs::read(&source).unwrap(), b"72.8 mg/dL\n");
    assert!(
        std::fs::read(source.with_extension("udf"))
            .unwrap()
            .ends_with(b"updated")
    );
}

#[test]
fn menu_entry_converts_a_selection_and_notifies_without_file_names() {
    let dir = tempfile::tempdir().unwrap();
    let (path, _, notified) = fake_desktop(dir.path());
    let data = dir.path().join("veri klasörü");
    let config = dir.path().join("ayarlar");
    let menu = |action: &str| {
        let output = udfora()
            .args(["menu", action, "--lang", "tr"])
            .env("HOME", dir.path())
            .env("XDG_DATA_HOME", &data)
            .env("XDG_CONFIG_HOME", &config)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        stdout(&output)
    };
    menu("install");
    assert_eq!(menu("install").lines().count(), 9, "repeatable");
    assert!(config.join("caja/scripts/UDF'ye dönüştür ve aç").is_file());
    assert!(!data.join("caja").exists());
    assert!(data.join("Thunar/sendto/udfora-convert.desktop").is_file());

    let folder = dir.path().join("Evrak %20 'ğ' #");
    write(&folder, "-gizli müvekkil.docx", &docx(1));
    write(&folder, "kilitli.pdf", &password_protected_pdf());
    write(&folder, "--son.docx", &docx(1));
    let status = Command::new(data.join("nautilus/scripts/UDF'ye dönüştür"))
        .args(["-gizli müvekkil.docx", "kilitli.pdf", "--son.docx"])
        .current_dir(&folder)
        .env("PATH", &path)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(10));
    assert!(folder.join("-gizli müvekkil.udf").exists());
    assert!(folder.join("--son.udf").exists(), "the batch went on");
    let text = wait_for(&notified);
    assert!(text.contains("2 dönüştürüldü, 1 dönüştürülemedi"), "{text}");
    assert!(text.contains("parola"), "{text}");
    assert!(!text.contains("müvekkil"), "{text}");

    menu("uninstall");
    only_manager_directories(&data, DATA_DIRS);
    only_manager_directories(&config, &["caja/scripts"]);
}

#[test]
fn live_nemo_directory_survives_reinstall_and_collision_notice_requires_no_shell() {
    use std::os::unix::fs::MetadataExt;

    let dir = tempfile::tempdir().unwrap();
    let (path, opened, notified) = fake_desktop(dir.path());
    let data = dir.path().join("share");
    let actions = data.join("nemo/actions");
    std::fs::create_dir_all(&actions).unwrap();
    let watcher = std::fs::File::open(&actions).unwrap();
    let menu = |action: &str| {
        let run = udfora()
            .args(["menu", action, "--lang", "en"])
            .env("HOME", dir.path())
            .env("XDG_DATA_HOME", &data)
            .env("XDG_CONFIG_HOME", dir.path().join("config"))
            .output()
            .unwrap();
        assert!(run.status.success(), "{}", stderr(&run));
    };
    menu("install");
    let input = write(dir.path(), "Özel.txt", b"72.8");
    let udf = write(dir.path(), "Özel.udf", b"original");
    let status = Command::new(data.join("nautilus/scripts/Convert to UDF and Open"))
        .arg(&input)
        .env("PATH", &path)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(4));
    let text = wait_for(&notified);
    assert!(text.contains("already exists"), "{text}");
    assert!(
        !text.contains("--force") && !text.contains("--output") && !text.contains("Özel"),
        "{text}"
    );
    assert!(!opened.exists());
    assert_eq!(std::fs::read(udf).unwrap(), b"original");
    for _ in 0..2 {
        assert_eq!(std::fs::read_dir(&actions).unwrap().count(), 2);
        menu("uninstall");
        assert_eq!(std::fs::read_dir(&actions).unwrap().count(), 0);
        assert_eq!(
            watcher.metadata().unwrap().ino(),
            actions.metadata().unwrap().ino()
        );
        menu("install");
    }
}

#[test]
fn packaging_scripts_install_twice_and_uninstall_completely() {
    let dir = tempfile::tempdir().unwrap();
    let packaging = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/linux");
    let run_script = |name: &str| {
        let output = Command::new("sh")
            .arg(packaging.join(name))
            .arg(env!("CARGO_BIN_EXE_udfora"))
            .env("HOME", dir.path())
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
    };
    let share = dir.path().join(".local/share");
    run_script("install-context-menus.sh");
    run_script("install-context-menus.sh");
    assert!(share.join("kio/servicemenus/udfora.desktop").exists());
    run_script("uninstall-context-menus.sh");
    only_manager_directories(&share, DATA_DIRS);
    only_manager_directories(&dir.path().join(".config"), &["caja/scripts"]);
}

#[test]
fn audit_unavailable_desktop_notifications_keep_the_warning_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let source = write(dir.path(), "docket.pdf", &pdf(None));
    let output = udfora()
        .args([
            "convert", "--mode", "auto", "--notify", "--json", "--lang", "tr",
        ])
        .arg(&source)
        .current_dir(dir.path())
        .env("PATH", dir.path())
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["mode"], "visual_preservation");
    let warning = stderr(&output);
    assert!(
        warning.contains("düzenlenemez") && warning.contains("aranamaz"),
        "{warning}"
    );
    assert!(!warning.contains("docket"));
    assert!(source.with_extension("udf").is_file());
}

#[test]
fn audit_right_click_reports_image_only_output_and_a_failed_file_association() {
    for lang in ["tr", "en"] {
        let dir = tempfile::tempdir().unwrap();
        let (_, _, notified) = fake_desktop(dir.path());
        let bin = dir.path().join("bin");
        for name in [
            "xdg-open",
            "gio",
            "gnome-open",
            "kde-open",
            "kde-open5",
            "wslview",
            "cygstart",
            "open",
        ] {
            script(&bin.join(name), "exit 4");
        }
        let source = write(dir.path(), "private-filing.pdf", &pdf(None));
        let output = udfora()
            .args([
                "convert", "--mode", "auto", "--open", "--notify", "--json", "--lang", lang,
            ])
            .arg(&source)
            .current_dir(dir.path())
            .env("PATH", &bin)
            .output()
            .unwrap();
        let notice = wait_for(&notified);
        assert!(
            source.with_extension("udf").is_file(),
            "{}",
            stderr(&output)
        );
        assert_eq!(output.status.code(), Some(1), "{notice}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["open_failed_count"], 1);
        assert_eq!(report["exit_code"], 1);
        assert_eq!(report["status"], "converted");
        assert!(!notice.contains("private-filing"));
        for hint in if lang == "tr" {
            ["düzenlenemez", "aranamaz", "açılamadı"]
        } else {
            ["edited", "searched", "could not be opened"]
        } {
            assert!(notice.contains(hint), "{notice}");
        }
    }
}

#[test]
fn audit_right_click_does_not_claim_success_for_unverified_pages_preview() {
    let dir = tempfile::tempdir().unwrap();
    let (path, opened, notified) = fake_desktop(dir.path());
    let pages = archive(&[
        ("Index/Document.iwa", b"synthetic"),
        ("QuickLook/Preview.pdf", &pdf(Some("PREVIEW"))),
    ]);
    let input = write(dir.path(), "private-note.pages", &pages);
    let output = udfora()
        .args([
            "convert", "--mode", "auto", "--open", "--notify", "--lang", "tr",
        ])
        .arg(&input)
        .env("PATH", path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(!input.with_extension("udf").exists() && !opened.exists());
    let notice = wait_for(&notified);
    assert!(
        notice.contains("önizleme") && notice.contains("PDF"),
        "{notice}"
    );
    assert!(!notice.contains("private-note") && !notice.contains("PREVIEW"));
}
