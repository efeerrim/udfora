//! The menu, CLI and desktop use the same conservative automatic decision by default.
use crate::support::*;

#[test]
fn renderer_detection_rejects_directory_relative_and_missing_overrides_without_disclosing_paths() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("not-my-private-renderer.exe");
    for candidate in [
        std::path::Path::new("soffice"),
        missing.as_path(),
        dir.path(),
    ] {
        let reply = udfora()
            .args(["formats", "--json"])
            .env("UDFORA_SOFFICE_PATH", candidate)
            .output()
            .unwrap();
        assert!(reply.status.success());
        let component = &json(&reply)["libreoffice"];
        assert_eq!(component["found"], false);
        assert!(component["kernel_isolation"].is_null());
        assert!(component["installation"].is_null());
        assert!(!stdout(&reply).contains("not-my-private-renderer"));
    }
}

#[test]
fn omitted_mode_adapts_to_the_document_and_never_waives_missing_content() {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes, expected) in [
        ("plain.docx", docx(1), Some("editable")),
        ("scan.pdf", pdf(None), Some("visual_preservation")),
        ("partial.docx", docx_with_missing_picture(), None),
    ] {
        let input = write(dir.path(), name, &bytes);
        let output = udfora()
            .args(["convert", "--json", "--allow-degraded"])
            .arg(&input)
            .output()
            .unwrap();
        let reply = json(&output);
        assert_eq!(reply["requested_mode"], "auto", "{name}");
        assert_eq!(std::fs::read(&input).unwrap(), bytes);
        assert_eq!(input.with_extension("udf").exists(), expected.is_some());
        if let Some(mode) = expected {
            assert!(output.status.success(), "{name}");
            assert_eq!(reply["mode"], mode);
            assert_eq!(reply["recommendation"]["recommended_mode"], mode);
            assert_eq!(reply["validation"]["structural"]["valid"], true);
        } else {
            assert_eq!(reply["status"], "failed");
            assert!(!output.status.success());
        }
    }
}

#[test]
#[cfg(target_os = "linux")]
fn opening_a_batch_reports_handoff_separately_and_never_claims_the_skipped_file_opened() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    script(
        &bin.join("xdg-mime"),
        r#"case "$2" in filetype) echo application/udf ;; default) echo udf-test.desktop ;; esac"#,
    );
    script(&bin.join("xdg-open"), "exit 0");
    script(&bin.join("notify-send"), "exit 0");
    let files: Vec<_> = (0..6)
        .map(|i| {
            write(
                dir.path(),
                &format!("file-{i}.txt"),
                "Ölçü 12,40\n".as_bytes(),
            )
        })
        .collect();
    let reply = udfora()
        .args([
            "convert", "--open", "--notify", "--json", "--lang", "en", "--",
        ])
        .args(&files)
        .env("PATH", &bin)
        .output()
        .unwrap();
    assert!(reply.status.success(), "{}", stderr(&reply));
    let report = json(&reply);
    assert_eq!(report["open_dispatched_count"], 5);
    assert_eq!(report["open_failed_count"], 0);
    assert_eq!(report["open_skipped_count"], 1);
    assert!(files.iter().all(|f| f.with_extension("udf").is_file()));
    assert!(!stdout(&reply).contains("file-"));
}

#[test]
#[cfg(target_os = "linux")]
fn archived_documents_never_reach_a_zip_handler_or_leak_to_menu_logs() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let attempted = dir.path().join("attempted");
    let private = "private-name-İ";
    let input = write(dir.path(), &format!("{private}.docx"), &docx(1));
    script(
        &bin.join("xdg-open"),
        &format!("touch '{}'", attempted.display()),
    );
    script(&bin.join("notify-send"), "exit 1");
    for (mime, handler) in [
        ("application/zip", "archive.desktop"),
        ("application/udf", ""),
    ] {
        script(
            &bin.join("xdg-mime"),
            &format!(
                r#"case "$2" in filetype) echo '{mime}' ;; default) echo '{handler}' ;; esac"#
            ),
        );
        let path = format!("{}:/usr/bin:/bin", bin.display());
        for structured in [false, true] {
            let mut command = udfora();
            command.args(["convert", "--open", "--notify", "--force", "--lang", "en"]);
            if structured {
                command.arg("--json");
            }
            let reply = command
                .arg(&input)
                .env("PATH", &path)
                .env_remove("DISPLAY")
                .env_remove("WAYLAND_DISPLAY")
                .output()
                .unwrap();
            assert_eq!(reply.status.code(), Some(1));
            assert!(input.with_extension("udf").is_file());
            assert!(!attempted.exists());
            assert!(!stderr(&reply).contains(private) && !stdout(&reply).contains(private));
            assert!(stderr(&reply).contains("Open With"));
            if structured {
                assert_eq!(json(&reply)["open_failed_count"], 1);
                assert_eq!(json(&reply)["status"], "converted");
            } else {
                assert!(reply.stdout.is_empty());
            }
        }
    }
}
