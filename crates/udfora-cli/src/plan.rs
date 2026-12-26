//! Decides which files a `convert` call covers and where each result goes, before any work starts.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use udfora_core::default_output_path;
use udfora_platform::format_for_extension;
use unicode_normalization::UnicodeNormalization;

const MAX_FILES: usize = 10_000;
const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFile {
    pub input: PathBuf,
    pub output: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    Unsupported,
    AlreadyUdf,
    SubfolderNotSearched,
}

impl SkipReason {
    pub fn code(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported_type",
            Self::AlreadyUdf => "already_udf",
            Self::SubfolderNotSearched => "subfolder_not_searched",
        }
    }
}

#[derive(Debug, Default)]
pub struct Plan {
    pub files: Vec<PlannedFile>,
    pub skipped: Vec<(PathBuf, SkipReason)>,
    pub unreadable: Vec<(PathBuf, io::Error)>,
    /// `false` only when the user named exactly one document.
    pub batch: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    OutputNeedsSingleDocument,
    OutputIsFolder,
    TooManyFiles(usize),
}

/// A document together with its position below the folder it was found in.
struct Source {
    path: PathBuf,
    subfolder: PathBuf,
}

pub fn plan(
    inputs: &[PathBuf],
    output: Option<&Path>,
    output_dir: Option<&Path>,
    recursive: bool,
) -> Result<Plan, PlanError> {
    let mut plan = Plan {
        batch: inputs.len() > 1,
        ..Plan::default()
    };
    let mut sources = Vec::new();
    for input in inputs {
        if is_document_folder(input) {
            plan.batch = true;
            scan(input, Path::new(""), recursive, 0, &mut sources, &mut plan)?;
        } else {
            sources.push(Source {
                path: input.clone(),
                subfolder: PathBuf::new(),
            });
        }
    }
    let mut seen = HashSet::new();
    sources.retain(|source| seen.insert(identity(&source.path)));

    if let Some(output) = output {
        if plan.batch {
            return Err(PlanError::OutputNeedsSingleDocument);
        }
        if output.is_dir() {
            return Err(PlanError::OutputIsFolder);
        }
        plan.files = sources
            .into_iter()
            .map(|source| PlannedFile {
                input: source.path,
                output: output.to_path_buf(),
            })
            .collect();
    } else {
        plan.files = assign_outputs(sources, output_dir);
    }
    Ok(plan)
}

/// Older Pages documents are folders on disk. Searching one would convert its preview picture as
/// if that were the document, so the engine gets the folder itself and refuses it.
fn is_document_folder(path: &Path) -> bool {
    let is_package = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pages"));
    path.is_dir() && !is_package
}

fn scan(
    folder: &Path,
    subfolder: &Path,
    recursive: bool,
    depth: usize,
    sources: &mut Vec<Source>,
    plan: &mut Plan,
) -> Result<(), PlanError> {
    let mut entries =
        match std::fs::read_dir(folder).and_then(Iterator::collect::<Result<Vec<_>, _>>) {
            Ok(entries) => entries,
            Err(err) => {
                plan.unreadable.push((folder.to_path_buf(), err));
                return Ok(());
            }
        };
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        if is_hidden_or_lock_file(&name) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            let is_link = entry.file_type().is_ok_and(|t| t.is_symlink());
            if is_document_folder(&path) && recursive && !is_link && depth < MAX_DEPTH {
                scan(
                    &path,
                    &subfolder.join(&name),
                    recursive,
                    depth + 1,
                    sources,
                    plan,
                )?;
            } else if is_document_folder(&path) {
                plan.skipped.push((path, SkipReason::SubfolderNotSearched));
            } else {
                plan.skipped.push((path, SkipReason::Unsupported));
            }
            continue;
        }
        match extension(&path).as_deref() {
            Some("udf") => plan.skipped.push((path, SkipReason::AlreadyUdf)),
            Some(known) if format_for_extension(known).is_some() => sources.push(Source {
                path,
                subfolder: subfolder.to_path_buf(),
            }),
            _ => plan.skipped.push((path, SkipReason::Unsupported)),
        }
        if sources.len() + plan.skipped.len() > MAX_FILES {
            return Err(PlanError::TooManyFiles(MAX_FILES));
        }
    }
    Ok(())
}

/// Word and LibreOffice leave lock files with document extensions next to an open document.
fn is_hidden_or_lock_file(name: &OsString) -> bool {
    let name = name.to_string_lossy();
    name.starts_with('.') || name.starts_with("~$")
}

fn extension(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

fn identity(path: &Path) -> PathBuf {
    std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// Two names that differ only in letter case or in how accents are encoded are the same file on
/// Windows and macOS, so they are treated as equal everywhere.
fn collision_key(path: &Path) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text = absolute.to_string_lossy();
    text.nfc().flat_map(char::to_lowercase).nfc().collect()
}

/// Gives every source its own output name. `a.docx` and `a.pdf` in one call become `a.docx.udf`
/// and `a.pdf.udf`; no output may land on a document that is itself part of the call.
fn assign_outputs(sources: Vec<Source>, output_dir: Option<&Path>) -> Vec<PlannedFile> {
    let default_output = |source: &Source| {
        let beside_source = default_output_path(&source.path);
        match (output_dir, beside_source.file_name()) {
            (Some(dir), Some(name)) => dir.join(&source.subfolder).join(name),
            _ => beside_source,
        }
    };
    let mut wanted: HashMap<String, usize> = HashMap::new();
    for source in &sources {
        *wanted
            .entry(collision_key(&default_output(source)))
            .or_default() += 1;
    }
    let mut taken: HashSet<String> = sources.iter().map(|s| collision_key(&s.path)).collect();

    let mut files = Vec::with_capacity(sources.len());
    for source in sources {
        let default = default_output(&source);
        let key = collision_key(&default);
        let mut output = default.clone();
        if wanted[&key] > 1 || taken.contains(&key) {
            let mut name = source.path.file_name().unwrap_or_default().to_os_string();
            name.push(".udf");
            output = default.with_file_name(name);
        }
        let first_choice = output.clone();
        let mut number = 2;
        while !taken.insert(collision_key(&output)) {
            let mut name = first_choice.file_stem().unwrap_or_default().to_os_string();
            name.push(format!("-{number}.udf"));
            output = first_choice.with_file_name(name);
            number += 1;
        }
        files.push(PlannedFile {
            input: source.path,
            output,
        });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outputs(inputs: &[&str], output_dir: Option<&str>) -> Vec<PathBuf> {
        let inputs: Vec<PathBuf> = inputs.iter().map(PathBuf::from).collect();
        plan(&inputs, None, output_dir.map(Path::new), false)
            .unwrap()
            .files
            .into_iter()
            .map(|f| f.output)
            .collect()
    }

    #[test]
    fn output_names_never_collide_with_each_other_or_with_an_input() {
        assert_eq!(outputs(&["x/a.docx"], None), ["x/a.udf"].map(PathBuf::from));
        assert_eq!(
            outputs(&["x/a.docx", "x/a.pdf", "x/b.pdf"], None),
            ["x/a.docx.udf", "x/a.pdf.udf", "x/b.udf"].map(PathBuf::from)
        );
        // The first name would replace the second document of the same call.
        assert_eq!(
            outputs(&["x/a.docx", "x/a.udf"], None),
            ["x/a.docx.udf", "x/a.udf.udf"].map(PathBuf::from)
        );
        assert_eq!(
            outputs(
                &["x/Dilekçe.docx", "y/DİLEKÇE.docx", "y/dilekc\u{327}e.docx"],
                Some("o")
            ),
            [
                "o/Dilekçe.docx.udf",
                "o/DİLEKÇE.udf",
                "o/dilekc\u{327}e.docx-2.udf"
            ]
            .map(PathBuf::from)
        );
        assert_eq!(
            outputs(&["x/a.docx", "y/a.docx", "z/a.docx"], Some("o")),
            ["o/a.docx.udf", "o/a.docx-2.udf", "o/a.docx-3.udf"].map(PathBuf::from)
        );
        assert_eq!(
            outputs(&["x/a.docx", "x/./a.docx"], None),
            ["x/a.udf"].map(PathBuf::from)
        );
    }

    #[test]
    fn folders_are_searched_without_lock_files_links_or_silent_omissions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in [
            "b.PDF",
            "a.docx",
            "~$a.docx",
            ".gizli.docx",
            "foto.webp",
            "foto.xyz",
            "eski.udf",
            "alt/c.odt",
        ] {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        let inputs = [root.to_path_buf()];

        let flat = plan(&inputs, None, None, false).unwrap();
        let names = |plan: &Plan| -> Vec<String> {
            let relative = |f: &PlannedFile| f.input.strip_prefix(root).unwrap().to_path_buf();
            let mut names: Vec<_> = plan
                .files
                .iter()
                .map(|f| relative(f).display().to_string().replace('\\', "/"))
                .collect();
            names.sort();
            names
        };
        assert!(flat.batch);
        assert_eq!(names(&flat), ["a.docx", "b.PDF", "foto.webp"]);
        assert_eq!(
            flat.skipped,
            [
                (root.join("alt"), SkipReason::SubfolderNotSearched),
                (root.join("eski.udf"), SkipReason::AlreadyUdf),
                (root.join("foto.xyz"), SkipReason::Unsupported),
            ]
        );

        let deep = plan(&inputs, None, Some(Path::new("out")), true).unwrap();
        assert_eq!(names(&deep), ["a.docx", "alt/c.odt", "b.PDF", "foto.webp"]);
        assert!(
            deep.files
                .iter()
                .any(|f| f.output == Path::new("out/alt/c.udf"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn linked_folders_cannot_cause_an_endless_search() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.docx"), b"x").unwrap();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("loop")).unwrap();
        let found = plan(&[dir.path().to_path_buf()], None, None, true).unwrap();
        assert_eq!(found.files.len(), 1);
        assert_eq!(found.skipped.len(), 1);
    }

    #[test]
    fn one_output_name_cannot_serve_several_documents() {
        let inputs = [PathBuf::from("a.docx"), PathBuf::from("b.docx")];
        let error = plan(&inputs, Some(Path::new("o.udf")), None, false).unwrap_err();
        assert_eq!(error, PlanError::OutputNeedsSingleDocument);
        let dir = tempfile::tempdir().unwrap();
        let error = plan(&inputs[..1], Some(dir.path()), None, false).unwrap_err();
        assert_eq!(error, PlanError::OutputIsFolder);
    }
}
