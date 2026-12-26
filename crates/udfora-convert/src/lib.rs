pub mod analyze;
pub mod error;
pub mod external_renderer;
pub mod parsers;
pub mod pipeline;
pub mod prepare;
mod print_check;
pub mod recommend;

pub use error::{ConvertError, Result};
pub use external_renderer::{
    DetectedLocalRenderer, ExternalRendererKind, detect_local_libreoffice,
};
pub use pipeline::{
    AutoConversionOutcome, ConversionOptions, ConversionResult, convert_bytes,
    convert_bytes_with_hint, convert_file, convert_file_auto,
};
pub use recommend::{
    ConversionRecommendation, FormatCapabilities, ModeSupport, RecommendationConfidence,
    SOURCE_FORMATS, format_capabilities, recommend_conversion, recommend_conversion_with_options,
};
