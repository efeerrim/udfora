use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Read};

use zip::ZipArchive;

use crate::diagnostics::sanitize_text_for_log;
use crate::error::{CoreError, Result};
use crate::limits::SecurityLimits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZipEntryPolicy {
    /// Only flat files at the archive root are permitted (strict UDF convention).
    RootOnly,
    /// Relative subdirectories are permitted, without traversal, backslashes, or absolute paths (DOCX).
    AllowSubdirectories,
}

#[derive(Debug, Clone)]
pub struct SafeZipEntry {
    pub name: String,
    pub compressed_size: u64,
    pub bytes: Vec<u8>,
}

/// Hardened in-memory view of a ZIP archive read under strict ZIP-bomb, aggregate-ratio,
/// overlapping-stream, path-traversal, duplicate-entry, and encryption protections.
#[derive(Debug, Clone)]
pub struct SafeZipArchive {
    entries: BTreeMap<String, SafeZipEntry>,
    entry_order: Vec<String>,
    total_uncompressed_bytes: u64,
}

/// Checks EOCD central-directory record count before allocating any `ZipArchive` entry maps
/// so minimal-header central-directory bombs fail before heap allocation.
fn precheck_zip_eocd_entry_count(bytes: &[u8], max_entries: usize) -> Result<()> {
    // Search backwards up to 64 KiB + 22 bytes for EOCD signature PK\x05\x06.
    const EOCD_SIG: &[u8; 4] = b"PK\x05\x06";
    let search_start = bytes.len().saturating_sub(65_557);
    let tail = &bytes[search_start..];
    if let Some(rel) = tail.windows(4).rposition(|w| w == EOCD_SIG) {
        let pos = search_start + rel;
        if pos + 22 <= bytes.len() {
            let total_entries = u16::from_le_bytes([bytes[pos + 10], bytes[pos + 11]]) as usize;
            if total_entries != u16::MAX as usize && total_entries > max_entries {
                return Err(CoreError::SecurityLimitExceeded(format!(
                    "archive EOCD entry count {total_entries} exceeds limit {max_entries}"
                )));
            }
        }
    }
    Ok(())
}

/// Lightweight ZIP entry-name inspection without decompressing full archive contents.
pub fn inspect_zip_entry_names(
    bytes: &[u8],
    limits: &SecurityLimits,
) -> Result<(Vec<String>, Option<Vec<u8>>)> {
    if bytes.len() as u64 > limits.max_compressed_bytes {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "compressed archive size {} exceeds limit {}",
            bytes.len(),
            limits.max_compressed_bytes
        )));
    }
    precheck_zip_eocd_entry_count(bytes, limits.max_archive_entries)?;

    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| CoreError::MalformedArchive(format!("invalid ZIP container: {e}")))?;

    if archive.has_duplicate_names() {
        return Err(CoreError::UnsafeArchiveEntry(
            "duplicate ZIP entry names detected in central directory".to_string(),
        ));
    }
    if archive.len() > limits.max_archive_entries {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "archive entry count {} exceeds limit {}",
            archive.len(),
            limits.max_archive_entries
        )));
    }

    let mut names = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let name = archive
            .name_for_index(i)
            .ok_or_else(|| CoreError::MalformedArchive(format!("missing ZIP entry name #{i}")))?
            .map_err(|e| CoreError::MalformedArchive(format!("invalid ZIP entry name #{i}: {e}")))?
            .into_owned();
        validate_entry_name(&name, ZipEntryPolicy::AllowSubdirectories)?;
        names.push(name);
    }

    let mut mimetype = None;
    if names.iter().any(|n| n == "mimetype")
        && let Ok(file) = archive.by_name("mimetype")
        && !file.encrypted()
    {
        let mut buf = Vec::new();
        let _ = file.take(256).read_to_end(&mut buf);
        mimetype = Some(buf);
    }

    Ok((names, mimetype))
}

impl SafeZipArchive {
    pub fn from_bytes(
        bytes: &[u8],
        limits: &SecurityLimits,
        policy: ZipEntryPolicy,
    ) -> Result<Self> {
        if bytes.len() as u64 > limits.max_compressed_bytes {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "compressed archive size {} exceeds limit {}",
                bytes.len(),
                limits.max_compressed_bytes
            )));
        }

        precheck_zip_eocd_entry_count(bytes, limits.max_archive_entries)?;

        let cursor = Cursor::new(bytes);
        let mut archive = ZipArchive::new(cursor)
            .map_err(|e| CoreError::MalformedArchive(format!("invalid ZIP container: {e}")))?;

        // `zip` stores entries in an IndexMap; explicitly reject duplicates detected at parse time.
        if archive.has_duplicate_names() {
            return Err(CoreError::UnsafeArchiveEntry(
                "duplicate ZIP entry names detected in central directory".to_string(),
            ));
        }

        if archive.len() > limits.max_archive_entries {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "archive entry count {} exceeds limit {}",
                archive.len(),
                limits.max_archive_entries
            )));
        }

        let mut seen = HashSet::with_capacity(archive.len());
        let mut byte_ranges: Vec<(u64, u64)> = Vec::with_capacity(archive.len());
        let mut entries = BTreeMap::new();
        let mut entry_order = Vec::with_capacity(archive.len());
        let mut total_uncompressed_bytes: u64 = 0;

        for idx in 0..archive.len() {
            let file = archive.by_index(idx).map_err(|e| {
                CoreError::MalformedArchive(format!("failed to read ZIP entry #{idx}: {e}"))
            })?;

            let name = file
                .name()
                .map_err(|e| {
                    CoreError::UnsafeArchiveEntry(format!("invalid entry name encoding: {e}"))
                })?
                .into_owned();
            validate_entry_name(&name, policy)?;

            let safe_name = sanitize_text_for_log(&name, 96);
            if !seen.insert(name.clone()) {
                return Err(CoreError::UnsafeArchiveEntry(format!(
                    "duplicate ZIP entry detected: {safe_name}"
                )));
            }

            if file.encrypted() {
                return Err(CoreError::UnsafeArchiveEntry(
                    "encrypted ZIP entries are not supported".to_string(),
                ));
            }

            let compressed_size = file.compressed_size();
            let data_start = file.data_start();

            if file.is_dir() {
                if policy == ZipEntryPolicy::RootOnly {
                    return Err(CoreError::UnsafeArchiveEntry(format!(
                        "directory entry not allowed in flat archive: {safe_name}"
                    )));
                }
                continue;
            }

            // Detect overlapping compressed data streams (Fifield "better zip bomb" defense).
            if compressed_size > 0
                && let Some(start) = data_start
            {
                let data_end = start.saturating_add(compressed_size);
                byte_ranges.push((start, data_end));
            }

            // Never trust declared uncompressed size alone; bound the decompressor stream.
            let remaining_budget = limits
                .max_uncompressed_total_bytes
                .saturating_sub(total_uncompressed_bytes);
            let entry_cap = limits.max_entry_bytes.min(remaining_budget);

            let mut buf = Vec::new();
            let mut limited = file.take(entry_cap.saturating_add(1));
            limited.read_to_end(&mut buf).map_err(|e| {
                CoreError::MalformedArchive(format!(
                    "failed to decompress entry '{safe_name}': {e}"
                ))
            })?;

            let actual_size = buf.len() as u64;
            if actual_size > entry_cap {
                return Err(CoreError::SecurityLimitExceeded(format!(
                    "archive entry '{safe_name}' exceeded decompressed byte limit ({entry_cap} bytes)"
                )));
            }

            // Per-entry ratio check (lower threshold to 16 KiB to block fleets of small bombs).
            const ENTRY_RATIO_MIN_BYTES: u64 = 16 * 1024;
            if actual_size > ENTRY_RATIO_MIN_BYTES {
                let effective_compressed = compressed_size.max(1);
                let ratio = actual_size / effective_compressed;
                if ratio > limits.max_compression_ratio {
                    return Err(CoreError::SecurityLimitExceeded(format!(
                        "suspected ZIP bomb in entry '{safe_name}': compression ratio {ratio}x exceeds limit {}x",
                        limits.max_compression_ratio
                    )));
                }
            }

            total_uncompressed_bytes = total_uncompressed_bytes.saturating_add(actual_size);
            entry_order.push(name.clone());
            entries.insert(
                name.clone(),
                SafeZipEntry {
                    name,
                    compressed_size,
                    bytes: buf,
                },
            );
        }

        // Reject overlapping compressed streams across archive entries.
        byte_ranges.sort_unstable();
        for pair in byte_ranges.windows(2) {
            if pair[0].1 > pair[1].0 {
                return Err(CoreError::SecurityLimitExceeded(
                    "overlapping ZIP entry data ranges detected (suspected parser-differential bomb)"
                        .to_string(),
                ));
            }
        }

        // Aggregate archive-wide compression-ratio check (defeats many small <16 KiB zero entries).
        const AGG_RATIO_MIN_BYTES: u64 = 64 * 1024;
        if total_uncompressed_bytes > AGG_RATIO_MIN_BYTES {
            let agg_ratio = total_uncompressed_bytes / (bytes.len().max(1) as u64);
            if agg_ratio > limits.max_compression_ratio {
                return Err(CoreError::SecurityLimitExceeded(format!(
                    "suspected aggregate ZIP bomb: total ratio {agg_ratio}x exceeds limit {}x",
                    limits.max_compression_ratio
                )));
            }
        }

        Ok(Self {
            entries,
            entry_order,
            total_uncompressed_bytes,
        })
    }

    pub fn entry_names(&self) -> &[String] {
        &self.entry_order
    }

    pub fn get(&self, name: &str) -> Option<&SafeZipEntry> {
        self.entries.get(name)
    }

    pub fn get_bytes(&self, name: &str) -> Option<&[u8]> {
        self.entries.get(name).map(|e| e.bytes.as_slice())
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_uncompressed_bytes(&self) -> u64 {
        self.total_uncompressed_bytes
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &SafeZipEntry)> {
        self.entries.iter()
    }
}

pub fn validate_entry_name(name: &str, policy: ZipEntryPolicy) -> Result<()> {
    if name.is_empty() {
        return Err(CoreError::UnsafeArchiveEntry(
            "empty archive entry name".to_string(),
        ));
    }
    if name.chars().any(char::is_control) || name.contains('\\') {
        return Err(CoreError::UnsafeArchiveEntry(
            "forbidden control or backslash character in archive entry name".to_string(),
        ));
    }
    if name.starts_with('/') {
        return Err(CoreError::UnsafeArchiveEntry(format!(
            "absolute path entry rejected: {}",
            sanitize_text_for_log(name, 96)
        )));
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(CoreError::UnsafeArchiveEntry(format!(
            "drive-qualified path entry rejected: {}",
            sanitize_text_for_log(name, 96)
        )));
    }

    for segment in name.split('/') {
        if segment == ".." {
            return Err(CoreError::UnsafeArchiveEntry(format!(
                "path traversal component rejected: {}",
                sanitize_text_for_log(name, 96)
            )));
        }
    }

    if policy == ZipEntryPolicy::RootOnly && name.contains('/') {
        return Err(CoreError::UnsafeArchiveEntry(format!(
            "nested path entry rejected in root-only archive: {}",
            sanitize_text_for_log(name, 96)
        )));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let opts =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for (name, data) in entries {
                zw.start_file(*name, opts).unwrap();
                zw.write_all(data).unwrap();
            }
            zw.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn rejects_path_traversal_entries() {
        let z = make_zip(&[("../evil.xml", b"boom")]);
        let err = SafeZipArchive::from_bytes(
            &z,
            &SecurityLimits::default(),
            ZipEntryPolicy::AllowSubdirectories,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::UnsafeArchiveEntry(_)));
    }

    #[test]
    fn rejects_zip_bomb_compression_ratio() {
        let zeros = vec![0u8; 2 * 1024 * 1024];
        let z = make_zip(&[("content.xml", &zeros)]);
        let limits = SecurityLimits {
            max_compression_ratio: 50,
            ..Default::default()
        };
        let err = SafeZipArchive::from_bytes(&z, &limits, ZipEntryPolicy::RootOnly).unwrap_err();
        assert!(matches!(err, CoreError::SecurityLimitExceeded(_)));
    }

    #[test]
    fn rejects_fleet_of_small_zero_entries_via_aggregate_ratio() {
        let zeros = vec![0u8; 15 * 1024]; // each individually < 16 KiB per-entry threshold
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let opts =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for i in 0..80 {
                zw.start_file(format!("e{i}.bin"), opts).unwrap();
                zw.write_all(&zeros).unwrap();
            }
            zw.finish().unwrap();
        }
        let z = cursor.into_inner();
        let limits = SecurityLimits {
            max_compression_ratio: 20,
            ..Default::default()
        };
        let err = SafeZipArchive::from_bytes(&z, &limits, ZipEntryPolicy::AllowSubdirectories)
            .unwrap_err();
        assert!(matches!(err, CoreError::SecurityLimitExceeded(_)));
    }

    #[test]
    fn rejects_nested_entries_when_root_only() {
        let z = make_zip(&[("sub/content.xml", b"<template/>")]);
        let err =
            SafeZipArchive::from_bytes(&z, &SecurityLimits::default(), ZipEntryPolicy::RootOnly)
                .unwrap_err();
        assert!(matches!(err, CoreError::UnsafeArchiveEntry(_)));
    }
}
