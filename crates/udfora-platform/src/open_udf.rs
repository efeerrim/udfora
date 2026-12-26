use std::path::Path;

use sha2::{Digest, Sha256};
use udfora_core::{
    SecurityLimits, SourceFormat, detect_format_from_bytes_with_hint, io_safe::read_file_bounded,
    redact_path_for_log,
};

use crate::{PlatformError, Result};

/// Opens a directory, never a document or executable in place of it.
pub fn open_output_folder(directory: &Path) -> Result<()> {
    let absolute = std::path::absolute(directory)?;
    if !absolute.is_dir() {
        return Err(PlatformError::MissingFile(redact_path_for_log(directory)));
    }
    open::that_detached(&absolute).map_err(|_| PlatformError::FolderOpenFailed)
}

/// Opens a `.udf` document with the program the user has chosen for that file type.
///
/// Desktop openers pick a program from the file's content as well as its name, so a script or
/// shortcut renamed to `.udf` could be started. The content is therefore checked first.
pub fn open_udf_in_default_app(path: &Path) -> Result<()> {
    hand_off(path, None)
}

/// Fingerprint of the bytes that passed validation. Keep it in memory only.
pub fn udf_digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// The destination may have been replaced while other jobs were running.
/// Check the exact file again before handing a path to the OS.
pub fn open_verified_udf(path: &Path, digest: &[u8; 32]) -> Result<()> {
    hand_off(path, Some(digest))
}

fn hand_off(path: &Path, expected: Option<&[u8; 32]>) -> Result<()> {
    // An absolute path cannot be mistaken for an option by the opener, whatever the name is.
    let absolute = std::path::absolute(path)?;
    let checked = udf_digest(&ensure_real_udf(&absolute)?);
    if expected.is_some_and(|digest| digest != &checked) {
        return Err(PlatformError::OutputChanged);
    }
    #[cfg(target_os = "linux")]
    {
        check_association(&absolute)?;
        // MIME lookups can take seconds while a viewer starts for another file.
        // Match the exact bytes again without retaining two copies of the archive.
        let current = read_file_bounded(&absolute, SecurityLimits::default().max_compressed_bytes)
            .map_err(|_| PlatformError::OutputChanged)?;
        if udf_digest(&current) != checked {
            return Err(PlatformError::OutputChanged);
        }
    }
    open::that_detached(&absolute).map_err(document_open_error)
}

fn document_open_error(error: std::io::Error) -> PlatformError {
    // ShellExecuteExW reports ERROR_NO_ASSOCIATION via GetLastError.
    #[cfg(windows)]
    if error.raw_os_error() == Some(1155) {
        return PlatformError::NoUdfAssociation;
    }
    PlatformError::OpenFailed(format!("{:?}", error.kind()))
}

#[cfg(target_os = "linux")]
fn check_association(path: &Path) -> Result<()> {
    use std::process::Command;
    use std::time::{Duration, Instant};

    // Share the existing two 3-second budgets. A slow file-type probe must not
    // cause a second open request or bypass the default-application check.
    let deadline = Instant::now() + Duration::from_secs(6);
    // UDF is ZIP-based. On an unconfigured desktop xdg-open can report success
    // while showing an archive manager. Only hand off a UDF-specific association.
    let query = |kind: &str, value: &std::ffi::OsStr| {
        let mut command = Command::new("xdg-mime");
        command.args(["query", kind]).arg(value);
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(PlatformError::AssociationUnverified)?;
        crate::notify::desktop_call(command, remaining, None)
            .ok_or(PlatformError::AssociationUnverified)
    };
    let mime = query("filetype", path.as_os_str())?;
    if !matches!(
        mime.as_str(),
        "application/udf"
            | "application/x-udf"
            | "application/x-uyap-udf"
            | "application/vnd.uyap.udf"
    ) {
        return Err(PlatformError::NoUdfAssociation);
    }
    let desktop = query("default", mime.as_ref())?;
    if !desktop.ends_with(".desktop") || desktop.contains(['/', '\n', '\r']) {
        return Err(PlatformError::NoUdfAssociation);
    }
    Ok(())
}

fn ensure_real_udf(path: &Path) -> Result<Vec<u8>> {
    if !path.is_file() {
        return Err(PlatformError::MissingFile(redact_path_for_log(path)));
    }
    let not_udf = || PlatformError::NotUdfFile(redact_path_for_log(path));
    let has_udf_name = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("udf"));
    if !has_udf_name {
        return Err(not_udf());
    }
    let limits = SecurityLimits::default();
    let bytes = read_file_bounded(path, limits.max_compressed_bytes)?;
    match detect_format_from_bytes_with_hint(&bytes, Some("udf"), &limits) {
        Ok(SourceFormat::Udf) => Ok(bytes),
        _ => Err(not_udf()),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[cfg(windows)]
    #[test]
    fn missing_windows_handler_is_distinct_from_access_denied() {
        assert!(matches!(
            document_open_error(std::io::Error::from_raw_os_error(1155)),
            PlatformError::NoUdfAssociation
        ));
        assert!(matches!(
            document_open_error(std::io::Error::from_raw_os_error(5)),
            PlatformError::OpenFailed(_)
        ));
    }

    #[test]
    fn folder_opener_never_launches_an_ordinary_file() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(matches!(
            open_output_folder(file.path()),
            Err(PlatformError::MissingFile(_))
        ));
    }

    fn archive(entry: &str) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file(entry, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"<template/>").unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn a_different_udf_at_the_same_path_is_not_opened() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("output.udf");
        let validated = archive("content.xml");
        let mut other = validated.clone();
        other.extend_from_slice(b"changed");
        std::fs::write(&path, other).unwrap();
        assert!(matches!(
            open_verified_udf(&path, &udf_digest(&validated)),
            Err(PlatformError::OutputChanged)
        ));
    }

    #[test]
    fn only_files_with_udf_content_reach_the_system_opener() {
        let dir = tempfile::tempdir().unwrap();
        let check = |name: &str, contents: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, contents).unwrap();
            ensure_real_udf(&path)
        };

        assert!(check("dilekçe %20 #1.udf", &archive("content.xml")).is_ok());
        assert!(check("BÜYÜK.UDF", &archive("content.xml")).is_ok());

        for (name, contents) in [
            ("script.udf", b"#!/bin/sh\nrm -rf x\n".to_vec()),
            ("shortcut.udf", b"[Desktop Entry]\nExec=sh\n".to_vec()),
            ("word.udf", archive("word/document.xml")),
            ("empty.udf", Vec::new()),
            ("real-content.zip", archive("content.xml")),
        ] {
            assert!(
                matches!(check(name, &contents), Err(PlatformError::NotUdfFile(_))),
                "{name} must be refused"
            );
        }
        assert!(matches!(
            ensure_real_udf(&dir.path().join("yok.udf")),
            Err(PlatformError::MissingFile(_))
        ));
        assert!(matches!(
            ensure_real_udf(dir.path()),
            Err(PlatformError::MissingFile(_))
        ));
    }

    #[test]
    fn refusal_messages_do_not_reveal_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hasta-adi.udf");
        std::fs::write(&path, b"text").unwrap();
        let err = ensure_real_udf(&path).unwrap_err();
        for locale in [udfora_core::Locale::Tr, udfora_core::Locale::En] {
            assert!(!err.message(locale).contains("hasta-adi"));
        }
    }
}
