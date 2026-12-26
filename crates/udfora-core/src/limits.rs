use serde::{Deserialize, Serialize};

/// Hard resource and security limits enforced on every untrusted input document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityLimits {
    /// Maximum input file / compressed archive size in bytes.
    pub max_compressed_bytes: u64,
    /// Maximum total decompressed bytes across all entries in a ZIP archive.
    pub max_uncompressed_total_bytes: u64,
    /// Maximum decompressed bytes for any single ZIP entry.
    pub max_entry_bytes: u64,
    /// Maximum number of entries allowed in a ZIP archive.
    pub max_archive_entries: usize,
    /// Maximum allowed decompressed-to-compressed ratio once an entry exceeds 64 KiB.
    pub max_compression_ratio: u64,
    /// Maximum XML element nesting depth.
    pub max_xml_depth: usize,
    /// Maximum XML element node count.
    pub max_xml_nodes: usize,
    /// Maximum XML payload size in bytes (also governs max Base64-expanded `content.xml`).
    pub max_xml_bytes: usize,
    /// Maximum single decoded image size in bytes.
    pub max_image_bytes: usize,
    /// Maximum total raw image bytes before Base64 embedding (must stay <= 3/4 of `max_xml_bytes`).
    pub max_total_image_bytes: usize,
    /// Maximum pixel count (width * height) per image.
    pub max_image_pixels: u64,
    /// Maximum pixel dimension on either width or height axis.
    pub max_image_dimension: u32,
    /// Maximum normalized cells per table.
    pub max_table_cells: usize,
    /// Maximum columns allowed in a single table.
    pub max_table_columns: usize,
    /// Maximum PDF pages processed per document.
    pub max_pdf_pages: usize,
    /// Maximum wall-clock seconds allowed for an external local renderer (e.g. LibreOffice).
    pub max_external_render_secs: u64,
    /// Maximum diagnostics stored per report before truncating.
    pub max_diagnostics: usize,
}

impl Default for SecurityLimits {
    fn default() -> Self {
        Self {
            max_compressed_bytes: 64 * 1024 * 1024,
            max_uncompressed_total_bytes: 128 * 1024 * 1024,
            max_entry_bytes: 48 * 1024 * 1024,
            max_archive_entries: 2_048,
            max_compression_ratio: 100,
            max_xml_depth: 128,
            // 100-page real OOXML Word documents easily exceed 200k XML nodes while remaining safe under 1M.
            max_xml_nodes: 1_000_000,
            max_xml_bytes: 48 * 1024 * 1024,
            max_image_bytes: 24 * 1024 * 1024,
            // 32 MiB raw PNG/JPEG -> ~42.7 MiB Base64, safely inside max_xml_bytes (48 MiB)
            max_total_image_bytes: 32 * 1024 * 1024,
            max_image_pixels: 32_000_000,
            max_image_dimension: 12_000,
            max_table_cells: 100_000,
            max_table_columns: 256,
            max_pdf_pages: 500,
            max_external_render_secs: 90,
            max_diagnostics: 512,
        }
    }
}
