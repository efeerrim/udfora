//! `udfora convert`, `recommend` and `formats` as other programs and people see them.

use std::path::Path;

use crate::support::*;

/// `(file name, contents, extra arguments, exit code)`
type Case = (&'static str, Vec<u8>, &'static [&'static str], i32);

fn failing_cases() -> Vec<Case> {
    vec![
        ("missing-picture.docx", docx_with_missing_picture(), &[], 3),
        (
            "photo.png",
            b"\x89PNG\r\n\x1a\n".to_vec(),
            &["--mode", "editable"],
            5,
        ),
        ("sequence.heic", heic_sequence(), &["--mode", "auto"], 5),
        ("unknown.bin", vec![0, 1, 2, 3], &[], 5),
        ("scan.pdf", pdf(None), &["--mode", "editable"], 5),
        (
            "locked.pdf",
            password_protected_pdf(),
            &["--mode", "auto"],
            6,
        ),
        (
            "hostile.docx",
            archive(&[("word/document.xml", b"<x/>"), ("../evil", b"x")]),
            &[],
            8,
        ),
        ("cut.docx", docx(3)[..200].to_vec(), &[], 9),
        ("empty.docx", Vec::new(), &[], 9),
    ]
}

#[test]
fn every_failure_has_its_own_exit_code_and_a_plain_explanation_in_both_languages() {
    let dir = tempfile::tempdir().unwrap();
    for (name, contents, extra, expected) in failing_cases() {
        let input = write(dir.path(), name, &contents);
        let mut texts = Vec::new();
        for lang in ["tr", "en"] {
            let output = udfora()
                .args(["convert", "--lang", lang])
                .args(extra)
                .arg(&input)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(expected), "{name}");
            assert!(output.stdout.is_empty(), "{name}: no output path");
            let text = stderr(&output);
            assert!(text.contains(name), "{text}");
            assert!(
                !text.contains(dir.path().to_str().unwrap()),
                "folder names stay out of error messages: {text}"
            );
            assert!(!text.contains(TURKISH_TEXT), "document text leaked: {text}");
            texts.push(text);
        }
        assert_ne!(
            texts[0], texts[1],
            "{name} is explained in one language only"
        );
        assert!(!input.with_extension("udf").exists(), "{name}");
        assert_eq!(std::fs::read(&input).unwrap(), contents, "{name} changed");
    }
}

#[test]
fn missing_file_existing_output_and_wrong_usage_are_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let input = write(dir.path(), "a.docx", &docx(1));
    let path = input.to_str().unwrap();

    assert_eq!(run(["convert", "yok.docx"]).status.code(), Some(1));

    write(dir.path(), "a.udf", b"keep");
    assert_eq!(run(["convert", path]).status.code(), Some(4));
    assert_eq!(std::fs::read(dir.path().join("a.udf")).unwrap(), b"keep");
    assert_eq!(run(["convert", path, "--force"]).status.code(), Some(0));
    assert_ne!(std::fs::read(dir.path().join("a.udf")).unwrap(), b"keep");

    for wrong in [
        vec!["convert"],
        vec!["convert", path, "--dpi", "301"],
        vec!["convert", path, "--jobs", "0"],
        vec!["convert", path, path, "x.pdf", "--output", "o.udf"],
        vec!["convert", path, "--output", "o.udf", "--output-dir", "o"],
        vec!["unknown"],
        vec![],
    ] {
        for lang in ["tr", "en"] {
            let output = udfora().env("UDFORA_LANG", lang).args(&wrong).output();
            let output = output.unwrap();
            assert_eq!(output.status.code(), Some(2), "{wrong:?}");
            assert!(output.stdout.is_empty() && !output.stderr.is_empty());
            let as_json = run(wrong.iter().chain(&["--json", "--lang", lang]));
            assert_eq!(json(&as_json)["exit_code"], 2, "{wrong:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn failed_libreoffice_has_its_own_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let input = write(dir.path(), "a.docx", &docx(1));
    let fake = dir.path().join("bin/soffice");
    script(&fake, "exit 1");
    let output = udfora()
        .args(["convert", "--mode", "visual"])
        .arg(&input)
        .env("UDFORA_SOFFICE_PATH", &fake)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7), "{}", stderr(&output));
    assert!(!dir.path().join("a.udf").exists());
}

#[test]
fn stdout_holds_only_the_output_path_or_one_json_document() {
    let dir = tempfile::tempdir().unwrap();
    let input = write(dir.path(), "dilekçe.docx", &docx(2));
    let expected = dir.path().join("dilekçe.udf");

    let output = udfora().arg("convert").arg(&input).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), format!("{}\n", expected.display()));

    let output = udfora()
        .args(["convert", "--mode", "editable", "--json", "--force"])
        .arg(&input)
        .output()
        .unwrap();
    let value = json(&output);
    assert_eq!(value["status"], "converted");
    assert_eq!(value["exit_code"], 0);
    assert_eq!(value["mode"], "editable");
    assert_eq!(value["requested_mode"], "editable");
    assert_eq!(value["recommendation"], serde_json::Value::Null);
    assert_eq!(value["output_path"], expected.to_str().unwrap());
    assert_eq!(value["validation"]["structural"]["valid"], true);

    let missing = write(dir.path(), "eksik.docx", &docx_with_missing_picture());
    let output = udfora().args(["convert", "--json"]).arg(&missing).output();
    let value = json(&output.unwrap());
    assert_eq!(value["status"], "failed");
    assert_eq!(value["exit_code"], 3);
    let diagnostics = value["diagnostics"].as_array().unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|d| d["severity"] == "error" && !d["message_tr"].as_str().unwrap().is_empty()),
        "the reason for the refusal must be included: {value}"
    );
}

#[test]
fn degraded_output_is_written_only_on_request_and_never_reported_as_success() {
    let dir = tempfile::tempdir().unwrap();
    let input = write(dir.path(), "eksik.docx", &docx_with_missing_picture());
    let output = udfora()
        .args([
            "convert",
            "--mode",
            "editable",
            "--allow-degraded",
            "--lang",
            "tr",
        ])
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(dir.path().join("eksik.udf").exists());
    assert!(stderr(&output).contains("DİKKAT"), "{}", stderr(&output));
}

#[test]
fn rejected_advice_does_not_name_an_unavailable_mode_in_json() {
    let dir = tempfile::tempdir().unwrap();
    let input = write(dir.path(), "eksik.docx", &docx_with_missing_picture());
    let output = udfora()
        .args(["recommend", "--json"])
        .arg(input)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    let advice = json(&output);
    assert_eq!(advice["exit_code"], 3);
    assert_eq!(advice["editable_supported"], false);
    assert_eq!(advice["visual_supported"], false);
    assert!(advice["recommended_mode"].is_null());
    assert!(!dir.path().join("eksik.udf").exists());
}

#[test]
fn review_copy_help_explains_the_auto_mode_limit() {
    for (lang, warning) in [
        ("tr", "Otomatik mod eksik dosya yazmaz"),
        ("en", "Auto never writes an incomplete file"),
    ] {
        let output = run(["convert", "--lang", lang, "--help"]);
        assert!(output.status.success());
        let text = stdout(&output)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(text.contains(warning), "{lang}: {text}");
    }
}

#[test]
fn auto_mode_names_the_chosen_mode_and_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let scan = write(dir.path(), "tarama.pdf", &pdf(None));
    for (lang, mode) in [("tr", "Görsel Koruma"), ("en", "Visual Preservation")] {
        let output = udfora()
            .args(["convert", "--mode", "auto", "--force", "--lang", lang])
            .arg(&scan)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert!(stderr(&output).contains(mode), "{}", stderr(&output));
    }
    let output = udfora()
        .args(["convert", "--mode", "auto", "--force", "--json"])
        .arg(&scan)
        .output()
        .unwrap();
    let value = json(&output);
    assert_eq!(value["requested_mode"], "auto");
    assert_eq!(value["mode"], "visual_preservation");
    let reasons = value["recommendation"]["reasons_tr"].as_array().unwrap();
    assert!(!reasons.is_empty());

    let advice = udfora().args(["recommend", "--json"]).arg(&scan).output();
    assert_eq!(
        json(&advice.unwrap())["recommended_mode"],
        "visual_preservation"
    );
}

#[test]
fn batch_continues_after_failures_and_reports_every_file() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Gelen evrak");
    write(&folder, "a.docx", &docx(1));
    write(&folder, "a.pdf", &pdf(Some("Petition")));
    write(&folder, "bozuk.docx", b"PK\x03\x04 broken");
    write(&folder, "alt/c.docx", &docx(1));
    write(&folder, "foto.xyz", b"unknown");
    write(&folder, "~$a.docx", b"lock");
    let target = dir.path().join("Çıktı");

    let output = udfora()
        .args(["convert", "--json", "--recursive", "--jobs", "4"])
        .arg("--output-dir")
        .arg(&target)
        .arg(&folder)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(10));
    let value = json(&output);
    assert_eq!(value["summary"]["converted"], 3);
    assert_eq!(value["summary"]["failed"], 1);
    assert_eq!(value["skipped"][0]["reason"], "unsupported_type");
    let files = value["files"].as_array().unwrap();
    let names: Vec<String> = files
        .iter()
        .map(|f| {
            let input = Path::new(f["input"].as_str().unwrap());
            input.file_name().unwrap().to_str().unwrap().to_string()
        })
        .collect();
    assert_eq!(names, ["a.docx", "a.pdf", "c.docx", "bozuk.docx"]);

    // Both documents named "a" got their own file, and every output is a valid UDF.
    for name in ["a.docx.udf", "a.pdf.udf", "alt/c.udf"] {
        let check = udfora().arg("validate").arg(target.join(name)).output();
        assert_eq!(check.unwrap().status.code(), Some(0), "{name}");
    }
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 3);

    let again = udfora()
        .args(["convert", "--lang", "tr"])
        .arg("--output-dir")
        .arg(&target)
        .arg(&folder)
        .output()
        .unwrap();
    let text = stderr(&again);
    assert_eq!(again.status.code(), Some(10));
    assert!(
        text.contains("Sonuç: 0 dönüştürüldü, 3 dönüştürülemedi, 2 atlandı"),
        "{text}"
    );
}

#[test]
fn heif_requires_visual_or_auto_and_is_only_discovered_with_a_decoder() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = include_bytes!("../../../../tests/fixtures/blocks.heic");
    let file = write(dir.path(), "Fotoğraf.HEIF", bytes);
    let output = file.with_extension("udf");
    let editable = udfora()
        .args(["convert", "--mode", "editable"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(!editable.status.success());
    assert!(!output.exists());
    let auto = udfora()
        .args(["convert", "--mode", "auto", "--json"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(auto.status.success(), cfg!(feature = "heic"), "{auto:?}");
    assert_eq!(output.is_file(), cfg!(feature = "heic"));
    if cfg!(feature = "heic") {
        assert_eq!(json(&auto)["summary"]["converted"], 1);
        assert!(
            udfora()
                .arg("validate")
                .arg(output)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    assert_eq!(std::fs::read(file).unwrap(), bytes);
}

#[test]
fn folder_without_convertible_documents_is_not_a_success() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "notlar.xyz", b"x");
    let output = udfora().arg("convert").arg(dir.path()).output().unwrap();
    assert_eq!(output.status.code(), Some(5));
    assert!(output.stdout.is_empty());
}

#[test]
fn formats_lists_every_type_with_the_same_answer_in_both_languages() {
    let value = json(&run(["formats", "--json"]));
    let formats = value["formats"].as_array().unwrap();
    assert!(formats.len() >= 16);
    assert_eq!(
        formats.iter().any(|f| f["format"] == "heic"
            && f["extensions"] == serde_json::json!(["heic", "heif"])
            && f["visual"]["available"] == true
            && f["editable"]["supported"] == false),
        cfg!(feature = "heic")
    );
    let field = if cfg!(feature = "heic") {
        "limitations"
    } else {
        "not_supported"
    };
    assert_eq!(value[field][0]["extensions"][0], "heic");
    let found = value["libreoffice"]["found"].as_bool().unwrap();
    for format in formats {
        let mut supported = false;
        for mode in ["editable", "visual"] {
            let mode = &format[mode];
            supported |= mode["supported"].as_bool().unwrap();
            if mode["requires_libreoffice"] == true {
                assert_eq!(mode["available"], found, "{format}");
            } else {
                assert_eq!(mode["available"], mode["supported"], "{format}");
            }
        }
        assert!(supported, "{format}");
        let name = format["name"].as_str().unwrap();
        for lang in ["tr", "en"] {
            assert!(stdout(&run(["formats", "--lang", lang])).contains(name));
        }
    }
}

#[test]
fn control_characters_in_file_names_do_not_reach_the_terminal() {
    if cfg!(windows) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let name = "a\u{1b}[31m\u{202e}fdp.docx";
    let input = write(dir.path(), name, b"damaged");
    let output = udfora().arg("convert").arg(&input).output().unwrap();
    assert_ne!(output.status.code(), Some(0));
    let text = stderr(&output);
    assert!(
        !text.contains('\u{1b}') && !text.contains('\u{202e}'),
        "{text:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn names_that_are_not_valid_unicode_can_be_converted() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = tempfile::tempdir().unwrap();
    for name in [&b"a\xff.docx"[..], b"a\xfe.docx"] {
        std::fs::write(dir.path().join(OsStr::from_bytes(name)), docx(1)).unwrap();
    }
    let output = udfora()
        .args(["convert", "--json"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(json(&output)["summary"]["converted"], 2);
    let outputs = std::fs::read_dir(dir.path())
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension() == Some(OsStr::new("udf")))
        .count();
    assert_eq!(outputs, 2);
}

#[cfg(unix)]
#[test]
fn closing_the_pipe_early_is_not_an_error() {
    use std::process::Stdio;

    let mut child = udfora()
        .arg("formats")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty(), "{}", stderr(&output));
}

#[cfg(unix)]
#[test]
fn interrupting_a_batch_stops_it_and_leaves_only_complete_files() {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    const DOCUMENTS: usize = 400;
    let dir = tempfile::tempdir().unwrap();
    let temp = dir.path().join("tmp");
    std::fs::create_dir(&temp).unwrap();
    let folder = dir.path().join("evrak");
    let document = docx(400);
    for index in 0..DOCUMENTS {
        write(&folder, &format!("{index:03}.docx"), &document);
    }
    let outputs = || -> Vec<std::path::PathBuf> {
        let entries = std::fs::read_dir(&folder).unwrap();
        let paths = entries.map(|e| e.unwrap().path());
        paths
            .filter(|p| p.extension() != Some("docx".as_ref()))
            .collect()
    };

    let child = udfora()
        .args(["convert", "--json", "--jobs", "2", "--lang", "tr"])
        .arg(&folder)
        .env("TMPDIR", &temp)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while outputs().is_empty() {
        assert!(Instant::now() < deadline, "no conversion finished in time");
        std::thread::sleep(Duration::from_millis(5));
    }
    let signal = std::process::Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(signal.success());
    let output = child.wait_with_output().unwrap();

    assert_eq!(output.status.code(), Some(130), "{}", stderr(&output));
    let value = json(&output);
    let converted = value["summary"]["converted"].as_u64().unwrap() as usize;
    let cancelled = value["summary"]["cancelled"].as_u64().unwrap() as usize;
    assert!(cancelled > 0);
    assert_eq!(converted + cancelled, DOCUMENTS);
    let written = outputs();
    assert_eq!(
        written.len(),
        converted,
        "partial or temporary files remain"
    );
    for path in written {
        let check = udfora().arg("validate").arg(&path).output().unwrap();
        assert_eq!(check.status.code(), Some(0), "{}", path.display());
    }
    assert_eq!(std::fs::read_dir(&temp).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn formats_reports_isolation_without_disclosing_installation_paths() {
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("private-folder/soffice");
    script(&fake, "exit 1");
    let output = udfora()
        .args(["formats", "--json"])
        .env("UDFORA_SOFFICE_PATH", fake)
        .output()
        .unwrap();
    let info = &json(&output)["libreoffice"];
    assert_eq!(info["found"], true);
    assert!(!stdout(&output).contains("private-folder"));
    assert!(info["kernel_isolation"].is_boolean());
}
