use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::error::{CoreError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverwritePolicy {
    #[default]
    Forbid,
    Allow,
}

/// Computes the default `.udf` output path in the same directory as the source file,
/// preserving non-UTF-8 OS filename stems without colliding.
pub fn default_output_path(input: &Path) -> PathBuf {
    let parent = input.parent().unwrap_or_else(|| Path::new("."));
    let mut name = match input.file_stem() {
        Some(stem) if !stem.is_empty() => stem.to_os_string(),
        _ => std::ffi::OsString::from("document"),
    };
    name.push(".udf");
    parent.join(name)
}

/// Redacts directory paths and sensitive document stems for safe persistent logging.
pub fn redact_path_for_log(path: &Path) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_default();
    format!("<redacted{ext}>")
}

/// Atomically writes `bytes` to `output`, preventing partial files, accidental overwrites,
/// and any modification of `source_input` if provided.
pub fn write_atomic(
    output: &Path,
    bytes: &[u8],
    overwrite: OverwritePolicy,
    source_input: Option<&Path>,
) -> Result<()> {
    if let Some(src) = source_input
        && paths_refer_to_same_file(src, output)
    {
        return Err(CoreError::OutputMatchesInput);
    }

    if overwrite == OverwritePolicy::Forbid && output.symlink_metadata().is_ok() {
        return Err(CoreError::OutputAlreadyExists);
    }

    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;

    let mut tmp = NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;

    match overwrite {
        OverwritePolicy::Forbid => {
            tmp.persist_noclobber(output).map_err(|err| {
                if err.error.kind() == std::io::ErrorKind::AlreadyExists {
                    CoreError::OutputAlreadyExists
                } else {
                    CoreError::Io(err.error)
                }
            })?;
        }
        OverwritePolicy::Allow => {
            tmp.persist(output)
                .map_err(|err| CoreError::Io(err.error))?;
        }
    }

    Ok(())
}

/// Reads an input file up to `max_bytes` without allocating unbounded memory.
pub fn read_file_bounded(path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
    use std::io::Read;

    let meta = std::fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() {
        // Check symlink pointing to regular file, rejecting FIFOs, sockets, and device nodes.
        let target_meta = std::fs::metadata(path)?;
        if !target_meta.is_file() {
            return Err(CoreError::InvalidInput(
                "input path is not a regular file".to_string(),
            ));
        }
    }
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(CoreError::InvalidInput(
            "input path is not a regular file".to_string(),
        ));
    }
    if meta.len() > max_bytes {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "input file exceeds maximum allowed size ({} > {} bytes)",
            meta.len(),
            max_bytes
        )));
    }
    let mut out = Vec::with_capacity(meta.len().min(max_bytes) as usize);
    let mut reader = file.take(max_bytes.saturating_add(1));
    reader.read_to_end(&mut out)?;
    if out.len() as u64 > max_bytes {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "input stream exceeded maximum allowed size ({} bytes)",
            max_bytes
        )));
    }
    Ok(out)
}

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}
