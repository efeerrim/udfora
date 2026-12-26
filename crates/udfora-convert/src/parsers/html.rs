//! HTML pages, including Word and LibreOffice exports and web archives (MHTML).
//!
//! The page is read the way a browser without scripting would show it on paper. Nothing outside
//! the file is ever opened: images count only when they are embedded, and everything that is
//! lost is reported.

mod colors;
mod content;
mod convert;
mod css;
mod dom;
mod entities;
mod flow;
mod media;
mod names;
mod page;
mod report;
mod sanitize;
mod source;
mod style;
mod symbols;
mod table;
mod tokenizer;

use udfora_core::{DiagnosticCollector, SecurityLimits};
use udfora_document::Document;

use self::css::Stylesheet;
use self::dom::Dom;
use self::report::Report;
use self::source::Source;
use crate::error::Result;

struct Page {
    source: Source,
    dom: Dom,
    sheet: Stylesheet,
}

impl Page {
    fn read(bytes: &[u8], limits: &SecurityLimits, report: &mut Report) -> Result<Self> {
        let source = Source::load(bytes, limits, report)?;
        let dom = dom::parse(&source.text, limits, report)?;
        content::report_active_content(&dom, report);
        let archived_css = |element: &dom::Element| {
            let part = source.embedded(element.attr("href")?)?;
            Some(part.as_css()?.into_owned())
        };
        let sheet = style::collect_stylesheet(&dom, archived_css, limits, report)?;
        Ok(Self { source, dom, sheet })
    }
}

pub fn parse_html_bytes(
    bytes: &[u8],
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let mut report = Report::default();
    let page = Page::read(bytes, limits, &mut report)?;
    let document = convert::convert(&page.dom, &page.sheet, &page.source, limits, &mut report)?;
    report.flush(diagnostics);
    Ok(document)
}

/// Returns an inert copy of the HTML source that is safe to hand to the local renderer:
/// no active content and no reference that would read a file or the network.
pub fn sanitize_html_for_rendering(
    bytes: &[u8],
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Vec<u8>> {
    let mut report = Report::default();
    let page = Page::read(bytes, limits, &mut report)?;
    let html = sanitize::sanitize(&page.dom, &page.sheet, &page.source, limits, &mut report)?;
    report.flush(diagnostics);
    Ok(html)
}
