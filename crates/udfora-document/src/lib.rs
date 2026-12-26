pub mod model;
pub mod notation;
pub mod style;
pub mod table;
pub mod validate;

pub use model::{
    Block, Document, DocumentMetadata, DocumentStats, FieldElement, HeaderFooterKind,
    HeaderFooterSection, Hyperlink, ImageAnchor, ImageElement, ImageResource, Inline, PageLayout,
    PageMargins, PageOrientation, Paragraph, SignatureInfo, TextRun, UnsupportedElement,
};
pub use style::{
    Color, LineSpacing, ListItem, ListKind, ParagraphStyle, StyleDefinition, TabAlignment,
    TabLeader, TabStop, TextAlignment, TextStyle,
};
pub use table::{
    BorderEdge, BorderStyle, CellBorders, CellPadding, ColumnWidth, Table, TableCell, TableRow,
    VerticalAlign,
};
pub use validate::{ModelError, validate_document_invariants};
