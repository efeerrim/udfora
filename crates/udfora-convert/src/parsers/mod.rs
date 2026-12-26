//! Source-format parsers.
//!
//! Every parser turns untrusted bytes into the format-independent [`udfora_document::Document`]
//! and shares the same contract:
//!
//! - resource limits and unsafe input fail fast with `Err`, never with a soft diagnostic;
//! - anything that cannot be represented becomes an `UnsupportedElement` plus a bilingual
//!   diagnostic, never a silent omission;
//! - scripts, macros, and external references are never executed or fetched.

pub mod docx;
pub mod html;
pub mod odf;
pub mod pages;
pub mod pdf;
pub mod raster;
pub mod rtf;
pub mod txt;
pub mod xlsx;
