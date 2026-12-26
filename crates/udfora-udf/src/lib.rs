mod bands;
mod emoji_tr;
pub mod encoding;
pub mod error;
pub mod reader;
mod table_grid;
mod text;
pub mod utf16;
pub mod writer;

pub use bands::{is_page_number_field, is_page_total_field, without_page_numbers};

pub use error::{Result, UdfError};
pub use reader::{
    UdfInspection, UdfReadOutput, inspect_udf_bytes, inspect_udf_file, read_udf_bytes,
    read_udf_file,
};
pub use text::{UyapText, to_uyap_text};
pub use utf16::{Utf16OffsetMap, utf16_len};
pub use writer::{
    UdfWriteOptions, UdfWriteOutput, serialize_content_xml, uyap_link_url, write_udf_bytes,
};
