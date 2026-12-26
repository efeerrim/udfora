//! The generated menu files are read back the way each file manager reads them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use udfora_core::{Locale, SourceFormat};
use udfora_platform::{
    ContextMenuAction, MenuSystem, PlatformError, association, encode_reg_utf16le_bom,
    generate_kde_servicemenu, generate_nautilus_scripts, generate_nemo_actions,
    generate_quick_action, generate_windows_classic_reg, install_menu, source_formats,
    uninstall_menu,
};

const HARD_PATHS: [&str; 8] = [
    "/usr/bin/udfora",
    "/opt/my tools/udfora",
    "/home/a/Masaüstü/İş çantası ğüşöçı/udfora",
    "/opt/100% %F %% %u/udfora",
    "/opt/a'b\"c/udfora",
    "/opt/$HOME `id` $(id) #x;y&z|w/udfora",
    "/opt/back\\slash\\\\two\\n/udfora",
    "/opt/-rf --force/~*?[a]{b}!/udfora",
];

fn value_of<'a>(file: &'a str, key: &str) -> Vec<&'a str> {
    file.lines()
        .filter_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        .collect()
}

/// First stage of every key file reader: unescape the string value.
fn unescape_key_file_value(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('s') => out.push(' '),
            other => panic!("GLib rejects the escape {other:?} in {value}"),
        }
    }
    out
}

/// Second stage: split into arguments with double quotes and backslash escapes.
fn split_arguments(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current: Option<String> = None;
    let mut quoted = false;
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                quoted = !quoted;
                current.get_or_insert_default();
            }
            '\\' if quoted => {
                let next = chars.next().expect("dangling backslash");
                assert!(matches!(next, '\\' | '"' | '$' | '`'), "bad escape {next}");
                current.get_or_insert_default().push(next);
            }
            ' ' if !quoted => args.extend(current.take()),
            other => current.get_or_insert_default().push(other),
        }
    }
    assert!(!quoted, "unbalanced quotes in {line}");
    args.extend(current);
    args
}

#[test]
fn kde_menu_calls_the_exact_program_once_for_the_whole_selection() {
    for bin in HARD_PATHS {
        let menu = generate_kde_servicemenu(bin, Locale::Tr).unwrap();
        let exec = value_of(&menu, "Exec");
        assert_eq!(exec.len(), 2);
        for line in exec {
            let args = split_arguments(&unescape_key_file_value(line));
            // Dolphin and GIO try to locate the first executable before expanding %%.
            if bin.contains('%') {
                assert_eq!(&args[..2], &["/usr/bin/env", "-C"]);
                assert_eq!(args[3], "./udfora");
                assert_eq!(format!("{}/udfora", args[2].replace("%%", "%")), bin);
            } else {
                assert_eq!(args[0], bin);
            }
            for arg in &args[..args.len() - 1] {
                assert!(
                    !arg.replace("%%", "").contains('%'),
                    "field code left in {line}"
                );
            }
            assert_eq!(args.last().map(String::as_str), Some("%F"));
            assert_eq!(args[args.len() - 2], "--");
        }
    }
}

#[test]
fn nemo_action_calls_the_exact_program_even_with_token_like_paths() {
    let selection = ["/belge/-özel \"dosya\" %F.docx", "/belge/a\\b $x.pdf"];
    for bin in HARD_PATHS {
        for (_, action) in generate_nemo_actions(bin, Locale::En).unwrap() {
            let line = unescape_key_file_value(value_of(&action, "Exec")[0]);
            // Nemo 6.0 stops on the first unrecognised percent token. A literal %%
            // must be consumed exactly once, including when followed by an F.
            let prefix = line.strip_suffix("%F").unwrap();
            assert!(!prefix.replace("%%", "").contains('%'), "{line}");
            let files = selection.map(|path| {
                let escaped = path.replace('\\', "\\\\").replace('"', "\\\"");
                format!("\"{escaped}\"")
            });
            let args = split_arguments(&(prefix.replace("%%", "%") + &files.join(" ")));
            assert_eq!(args[0], bin);
            assert_eq!(args[args.len() - 2..], selection);
            assert_eq!(args[args.len() - 3], "--");
        }
    }
}

#[cfg(unix)]
mod executed {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use super::*;

    const FILES: [&str; 6] = [
        "-rf.docx",
        "--force",
        "iki  boşluk ğüşıöç.pdf",
        "a'b\"c`id`$(id).odt",
        "100% #1 %F.docx",
        "satır\nsonu.txt",
    ];

    /// A stand-in for udfora that records each call as NUL-terminated arguments.
    fn recorder(dir: &Path) -> (String, PathBuf) {
        let log = dir.join("calls.log");
        let bin_dir = dir.join("it's 100% \"ç\" $x `y` #\\z");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let bin = bin_dir.join("udfora");
        let script = "#!/bin/sh\nprintf 'CALL\\0' >>\"$UDFORA_TEST_LOG\"\n\
                      for a in \"$@\"; do printf '%s\\0' \"$a\" >>\"$UDFORA_TEST_LOG\"; done\nexit 5\n";
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        (bin.to_str().unwrap().to_string(), log)
    }

    fn assert_single_call_with_all_files(log: &Path) {
        let recorded = std::fs::read_to_string(log).unwrap();
        let args: Vec<&str> = recorded.split_terminator('\0').collect();
        assert_eq!(args.iter().filter(|a| **a == "CALL").count(), 1);
        assert_eq!(args[1], "convert");
        assert_eq!(args[args.len() - FILES.len() - 1], "--");
        assert_eq!(args[args.len() - FILES.len()..], FILES);
    }

    #[test]
    fn nautilus_script_passes_a_failing_batch_through_in_one_call() {
        let dir = tempfile::tempdir().unwrap();
        let (bin, log) = recorder(dir.path());
        for (name, script) in generate_nautilus_scripts(&bin, Locale::Tr).unwrap() {
            let path = dir.path().join(name);
            std::fs::write(&path, script).unwrap();
            let status = Command::new("sh")
                .arg(&path)
                .args(FILES)
                .env("UDFORA_TEST_LOG", &log)
                .status()
                .unwrap();
            assert_eq!(status.code(), Some(5), "the CLI's exit code is kept");
            assert_single_call_with_all_files(&log);
            std::fs::remove_file(&log).unwrap();
        }
    }

    #[test]
    fn finder_quick_action_is_valid_xml_and_its_script_calls_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let (bin, log) = recorder(dir.path());
        for action in ContextMenuAction::ALL {
            let (info, workflow) = generate_quick_action(&bin, action, Locale::Tr).unwrap();
            let options = || roxmltree::ParsingOptions {
                allow_dtd: true,
                ..Default::default()
            };
            let info = roxmltree::Document::parse_with_options(&info, options()).unwrap();
            assert!(
                info.descendants()
                    .any(|n| n.text() == Some(action.label(Locale::Tr)))
            );
            let workflow = roxmltree::Document::parse_with_options(&workflow, options()).unwrap();
            let script = workflow
                .descendants()
                .filter(|n| n.text() == Some("COMMAND_STRING"))
                .find_map(|key| key.next_sibling_element()?.text())
                .unwrap();
            let status = Command::new("/bin/sh")
                .args(["-c", script, "Automator"])
                .args(FILES)
                .env("UDFORA_TEST_LOG", &log)
                .status()
                .unwrap();
            assert_eq!(status.code(), Some(5));
            assert_single_call_with_all_files(&log);
            std::fs::remove_file(&log).unwrap();
        }
    }

    #[test]
    fn menu_files_get_the_permissions_file_managers_require() {
        let dir = tempfile::tempdir().unwrap();
        install_menu(MenuSystem::Linux, dir.path(), "/usr/bin/udfora", Locale::Tr).unwrap();
        let mode = |path: &str| {
            let meta = std::fs::metadata(dir.path().join(path)).unwrap();
            meta.permissions().mode() & 0o777
        };
        assert_eq!(mode("kio/servicemenus/udfora.desktop"), 0o755);
        assert_eq!(mode("nautilus/scripts/UDF'ye dönüştür"), 0o755);
        assert_eq!(mode("nemo/actions/udfora-convert.nemo_action"), 0o644);
    }
}

#[test]
fn windows_command_reaches_the_program_with_one_quoted_file() {
    let exe = "C:\\Program Files\\Ödeme & Hukuk (x86)\\udfora.exe";
    let (install, uninstall) = generate_windows_classic_reg(exe, Locale::Tr).unwrap();

    let commands: Vec<String> = install
        .split("\r\n")
        .filter(|line| line.contains(" convert "))
        .map(|line| {
            let quoted = line
                .strip_prefix("@=\"")
                .unwrap()
                .strip_suffix('"')
                .unwrap();
            unescape_registry_string(quoted)
        })
        .collect();
    let extension_count: usize = source_formats()
        .filter_map(association)
        .map(|a| a.extensions.len())
        .sum();
    assert_eq!(commands.len(), extension_count * 2);
    for command in &commands {
        assert!(command.starts_with(&format!("\"{exe}\" convert ")));
        assert!(command.ends_with(" -- \"%1\""));
    }

    // Every key the install file creates is deleted by the uninstall file.
    for line in install.split("\r\n").filter(|l| l.starts_with("[HKEY")) {
        let key = line.trim_matches(['[', ']']).trim_end_matches("\\command");
        assert!(uninstall.contains(&format!("[-{key}]\r\n")), "{key}");
    }
    assert!(!install.contains("HKEY_LOCAL_MACHINE"));

    let encoded = encode_reg_utf16le_bom(&install);
    assert_eq!(encoded[..2], [0xFF, 0xFE]);
    let units: Vec<u16> = encoded[2..]
        .as_chunks()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    assert_eq!(String::from_utf16(&units).unwrap(), install);
}

fn unescape_registry_string(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => out.push(chars.next().expect("dangling backslash")),
            '"' => panic!("unescaped quote in {value}"),
            other => out.push(other),
        }
    }
    out
}

#[test]
fn paths_that_could_inject_menu_entries_are_refused() {
    let refused = |result: Result<(), PlatformError>| {
        assert!(matches!(result, Err(PlatformError::InvalidProgramPath(_))));
    };
    for bin in [
        "",
        "/a\nExec=evil",
        "/a\rb",
        "/a\0b",
        "/a\u{1b}[2J",
        "/a\u{85}b",
    ] {
        refused(generate_kde_servicemenu(bin, Locale::En).map(drop));
        refused(generate_nemo_actions(bin, Locale::En).map(drop));
        refused(generate_nautilus_scripts(bin, Locale::En).map(drop));
        refused(generate_windows_classic_reg(bin, Locale::En).map(drop));
        refused(generate_quick_action(bin, ContextMenuAction::ConvertToUdf, Locale::En).map(drop));
    }
    for exe in [
        "C:\\Udfora\\",
        "C:\\a\"b\\udfora.exe",
        "C:\\100%1\\udfora.exe",
    ] {
        refused(generate_windows_classic_reg(exe, Locale::En).map(drop));
    }
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, out);
            } else {
                let relative = path.strip_prefix(root).unwrap().to_path_buf();
                out.insert(relative, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(root, root, &mut out);
    out
}

#[test]
fn install_is_repeatable_and_uninstall_leaves_nothing_behind() {
    for system in [MenuSystem::Linux, MenuSystem::MacOs] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        install_menu(system, root, "/opt/a b/udfora", Locale::Tr).unwrap();
        let first = snapshot(root);
        assert!(!first.is_empty());
        install_menu(system, root, "/opt/a b/udfora", Locale::Tr).unwrap();
        assert_eq!(snapshot(root), first);

        // Changing the language replaces the entries instead of adding a second set.
        install_menu(system, root, "/opt/a b/udfora", Locale::En).unwrap();
        assert_eq!(snapshot(root).len(), first.len());

        let report = uninstall_menu(system, root).unwrap();
        assert!(!report.removed.is_empty());
        assert!(report.kept.is_empty());
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
        assert_eq!(uninstall_menu(system, root).unwrap().removed.len(), 0);
    }
}

#[test]
fn files_of_other_programs_are_never_replaced_or_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let scripts = dir.path().join("nautilus/scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    let same_name = scripts.join("Convert to UDF");
    let neighbour = scripts.join("Resize image");
    std::fs::write(&same_name, "#!/bin/sh\nother-tool\n").unwrap();
    std::fs::write(&neighbour, "#!/bin/sh\nresize\n").unwrap();
    let before = snapshot(dir.path());

    let result = install_menu(MenuSystem::Linux, dir.path(), "/usr/bin/udfora", Locale::En);
    assert!(matches!(result, Err(PlatformError::ForeignFile(_))));
    assert_eq!(snapshot(dir.path()), before);

    let report = uninstall_menu(MenuSystem::Linux, dir.path()).unwrap();
    assert_eq!(report.kept, [same_name]);
    assert_eq!(snapshot(dir.path()), before);
}

#[test]
fn every_convertible_format_is_offered_in_every_menu() {
    let formats: Vec<SourceFormat> = source_formats().collect();
    assert!(!formats.contains(&SourceFormat::Udf));
    let kde = generate_kde_servicemenu("/usr/bin/udfora", Locale::En).unwrap();
    let nemo = generate_nemo_actions("/usr/bin/udfora", Locale::En).unwrap();
    let (windows, _) = generate_windows_classic_reg("C:\\udfora.exe", Locale::En).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for format in formats {
        let known = association(format).unwrap();
        assert!(known.extensions.contains(&format.default_extension()));
        for extension in known.extensions {
            assert!(seen.insert(*extension), "{extension} listed twice");
            assert!(nemo[0].1.contains(&format!("{extension};")));
            assert!(windows.contains(&format!("\\.{extension}\\shell")));
        }
        for mime in known.mime_types {
            assert!(seen.insert(*mime), "{mime} listed twice");
            assert!(kde.contains(&format!("{mime};")));
        }
    }
}
