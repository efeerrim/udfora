//! Text content shared by ODT bodies, headers, footers, notes and spreadsheet cells.

use udfora_core::SourceFormat;
use udfora_document::{
    Block, FieldElement, Hyperlink, Inline, ListItem, ListKind, Paragraph, ParagraphStyle,
    TabAlignment, TabLeader, TabStop, TextRun, TextStyle, UnsupportedElement,
};

use super::lists::{
    LabelGap, LevelIndent, LevelStyle, MAX_LIST_LEVEL, native_bullet, outline_level,
};
use super::styles::{CaseTransform, Family, Resolved, Script, TextState, is_hidden_by_field};
use super::xml::{
    Ns, TEXT, XLINK, XML, XNode, attr, attr_is, attr_usize, child, elements, kind, raw_text,
};
use super::{Ctx, Parser, Place, notes};
use crate::error::Result;

/// The list position of a paragraph.
#[derive(Clone, Copy)]
pub(super) struct ListPosition<'a> {
    style: Option<XNode<'a>>,
    level: usize,
    run: usize,
    /// Number of paragraphs in the run when the outermost list element was opened.
    opened_at: usize,
    /// UYAP can number this list by itself without changing any number.
    native: bool,
}

#[derive(Clone, Copy)]
pub(super) struct ListEntry<'a> {
    position: ListPosition<'a>,
    /// Only the first paragraph of an item carries the number.
    numbered: bool,
    restart: Option<u32>,
}

/// Collects the inline content of one paragraph.
pub(super) struct Line {
    pub(super) inlines: Vec<Inline>,
    /// Blocks that float next to the paragraph in the source, such as text boxes.
    pub(super) after: Vec<Block>,
    base: TextStyle,
    /// ODF drops white space at the start of a paragraph and after another space.
    skip_space: bool,
    last_char: Option<char>,
    labelled: bool,
    hide_paragraph: bool,
    page_field: bool,
}

impl Line {
    pub(super) fn new(base: TextStyle) -> Self {
        Self {
            inlines: Vec::new(),
            after: Vec::new(),
            base,
            skip_space: true,
            last_char: None,
            labelled: false,
            hide_paragraph: false,
            page_field: false,
        }
    }

    fn push_run(&mut self, text: String, style: &TextStyle) {
        if text.is_empty() {
            return;
        }
        self.last_char = text.chars().next_back();
        let style = difference(&self.base, style);
        if let Some(Inline::TextRun(last)) = self.inlines.last_mut()
            && last.style == style
        {
            last.text.push_str(&text);
            return;
        }
        self.inlines.push(Inline::TextRun(TextRun { text, style }));
    }

    fn push_mark(&mut self, inline: Inline) {
        self.skip_space = false;
        self.last_char = None;
        self.inlines.push(inline);
    }

    fn has_visible_text(&self) -> bool {
        self.inlines.iter().any(|inline| match inline {
            Inline::TextRun(run) => !run.text.trim().is_empty(),
            Inline::Hyperlink(link) => link.runs.iter().any(|r| !r.text.trim().is_empty()),
            _ => false,
        })
    }
}

/// Keeps only what a run changes compared to its paragraph.
fn difference(base: &TextStyle, run: &TextStyle) -> TextStyle {
    fn changed<T: PartialEq + Clone>(base: &Option<T>, run: &Option<T>) -> Option<T> {
        if base == run { None } else { run.clone() }
    }
    TextStyle {
        font_family: changed(&base.font_family, &run.font_family),
        font_size_pt: changed(&base.font_size_pt, &run.font_size_pt),
        bold: changed(&base.bold, &run.bold),
        italic: changed(&base.italic, &run.italic),
        underline: changed(&base.underline, &run.underline),
        strikethrough: changed(&base.strikethrough, &run.strikethrough),
        foreground: changed(&base.foreground, &run.foreground),
        background: changed(&base.background, &run.background),
    }
}

impl<'a> Parser<'a> {
    pub(super) fn container(
        &mut self,
        node: XNode<'a>,
        ctx: &Ctx,
        out: &mut Vec<Block>,
    ) -> Result<()> {
        for child in elements(node) {
            self.block(child, ctx, out)?;
        }
        Ok(())
    }

    pub(super) fn block(&mut self, node: XNode<'a>, ctx: &Ctx, out: &mut Vec<Block>) -> Result<()> {
        match kind(node) {
            (Ns::Text, "p" | "h") => self.paragraph(node, ctx, None, out),
            (Ns::Text, "list") => self.list(node, ctx, None, out),
            (Ns::Text, "numbered-paragraph") => self.numbered_paragraph(node, ctx, out),
            (Ns::Table, "table") => self.table(node, ctx, out),
            (Ns::Text, "section") => self.section(node, ctx, out),
            (
                Ns::Text,
                "table-of-content" | "illustration-index" | "table-index" | "object-index"
                | "user-index" | "alphabetical-index" | "bibliography",
            ) => {
                if let Some(body) = child(node, TEXT, "index-body") {
                    self.note(&notes::INDEX_STATIC);
                    self.container(body, ctx, out)?;
                }
                Ok(())
            }
            (Ns::Text, "index-title") => self.container(node, ctx, out),
            (Ns::Draw | Ns::Dr3d, _) => self.block_drawing(node, ctx, out),
            (Ns::Office, "annotation") => {
                self.note(&notes::COMMENTS_OMITTED);
                Ok(())
            }
            (Ns::Text, "tracked-changes") => {
                self.tracked_changes(node);
                Ok(())
            }
            (Ns::Style, "region-left" | "region-center" | "region-right") => {
                self.header_region(node, ctx, out)
            }
            // Declarations and layout hints without any visible content.
            (
                Ns::Text,
                "sequence-decls"
                | "variable-decls"
                | "user-field-decls"
                | "dde-connection-decls"
                | "alphabetical-index-auto-mark-file"
                | "soft-page-break"
                | "change"
                | "change-start"
                | "change-end"
                | "bookmark"
                | "bookmark-start"
                | "bookmark-end"
                | "number",
            )
            | (Ns::Office, "forms" | "event-listeners" | "annotation-end" | "dde-source")
            | (
                Ns::Table,
                "calculation-settings"
                | "content-validations"
                | "label-ranges"
                | "named-expressions"
                | "database-ranges"
                | "data-pilot-tables"
                | "consolidation"
                | "dde-links"
                | "title"
                | "desc",
            ) => Ok(()),
            (_, name) => {
                let text = raw_text(node).trim().to_string();
                if text.is_empty() {
                    self.note(&notes::UNSUPPORTED_ELEMENT_EMPTY);
                    return Ok(());
                }
                self.spend_text(text.len())?;
                self.note(&notes::UNSUPPORTED_ELEMENT);
                out.push(Block::Unsupported(UnsupportedElement {
                    source_tag: name.to_string(),
                    reason: "unknown OpenDocument element".to_string(),
                    fallback_text: Some(text),
                }));
                Ok(())
            }
        }
    }

    fn section(&mut self, node: XNode<'a>, ctx: &Ctx, out: &mut Vec<Block>) -> Result<()> {
        if is_hidden_by_field(node) {
            self.note(&notes::HIDDEN_TEXT_OMITTED);
            return Ok(());
        }
        let style = self
            .styles
            .resolve(ctx.scope, Family::Section, attr(node, TEXT, "style-name"));
        if style.column_count > 1 {
            self.note(&notes::COLUMNS_FLATTENED);
        }
        for child in elements(node) {
            if kind(child) == (Ns::Text, "section-source") {
                // The linked file is never read; the stored copy of its text follows.
                self.note(&notes::EXTERNAL_BLOCKED);
            } else {
                self.block(child, ctx, out)?;
            }
        }
        Ok(())
    }

    fn header_region(&mut self, node: XNode<'a>, ctx: &Ctx, out: &mut Vec<Block>) -> Result<()> {
        let alignment = match node.tag_name().name() {
            "region-center" => udfora_document::TextAlignment::Center,
            "region-right" => udfora_document::TextAlignment::Right,
            _ => udfora_document::TextAlignment::Left,
        };
        let start = out.len();
        self.container(node, ctx, out)?;
        for block in &mut out[start..] {
            if let Block::Paragraph(p) = block {
                p.style.alignment.get_or_insert(alignment);
            }
        }
        Ok(())
    }

    fn tracked_changes(&mut self, node: XNode<'a>) {
        let mut inserted = 0;
        let mut deleted = 0;
        for change in elements(node).flat_map(elements) {
            match kind(change) {
                (Ns::Text, "insertion") => inserted += 1,
                (Ns::Text, "deletion") => deleted += 1,
                _ => {}
            }
        }
        self.note_many(&notes::INSERTIONS_KEPT, inserted);
        self.note_many(&notes::DELETIONS_OMITTED, deleted);
    }

    pub(super) fn paragraph(
        &mut self,
        node: XNode<'a>,
        ctx: &Ctx,
        entry: Option<ListEntry<'a>>,
        out: &mut Vec<Block>,
    ) -> Result<()> {
        let style_name = attr(node, TEXT, "style-name");
        let style = self
            .styles
            .resolve(ctx.scope, Family::Paragraph, style_name);
        let mut state = style.text.clone();
        let mut layout = style.paragraph.clone();
        if let Some(cell) = &ctx.cell {
            state = cell.text.clone();
            if let Some(name) = style_name {
                self.styles
                    .apply_text_chain(ctx.scope, Family::Paragraph, name, &mut state);
                layout.alignment = layout.alignment.or(cell.paragraph.alignment);
            } else {
                layout = cell.paragraph.clone();
            }
        }
        let default_text_style = TextStyle {
            background: None,
            ..state.style.clone()
        };
        if state.style.background.is_none() {
            state.style.background = style.paragraph_background;
        }

        let mut line = Line::new(default_text_style.clone());
        self.label(node, ctx, entry, &style, &state, &mut layout, &mut line)?;
        self.inlines(node, &state, ctx, &mut line)?;
        if line.hide_paragraph {
            self.note(&notes::HIDDEN_TEXT_OMITTED);
            return Ok(());
        }
        if state.hidden && line.inlines.is_empty() && line.after.is_empty() {
            return Ok(());
        }
        if state.effects_dropped {
            self.note(&notes::TEXT_EFFECTS_DROPPED);
        }
        if style.paragraph_border {
            self.note(&notes::PARAGRAPH_BORDER_DROPPED);
        }
        if line.page_field && line.has_visible_text() {
            self.note(&notes::PAGE_NUMBER_SPLIT);
        }
        if !self.tabs_relative_to_indent {
            let indent = layout.left_indent_pt.unwrap_or(0.0);
            for tab in &mut layout.tabs {
                tab.position_pt -= indent;
            }
        }
        layout.tabs.retain(|t| t.position_pt >= 0.0);

        layout.page_break_before = ctx.is_flow() && self.enter_flow(&style, out);
        if ctx.is_flow() && style.restarts_page_number {
            self.note(&notes::PAGE_NUMBER_RESTART);
        }
        let only_floating = line.inlines.is_empty() && !line.after.is_empty();
        if only_floating {
            if layout.page_break_before {
                out.push(Block::PageBreak);
            }
        } else {
            out.push(Block::Paragraph(Paragraph {
                style_name: Some("hvl-default".to_string()),
                style: layout,
                default_text_style,
                inlines: line.inlines,
            }));
        }
        out.append(&mut line.after);
        if ctx.is_flow() && style.break_after {
            self.flow.pending_break = true;
        }
        Ok(())
    }

    fn inlines(
        &mut self,
        node: XNode<'a>,
        state: &TextState,
        ctx: &Ctx,
        line: &mut Line,
    ) -> Result<()> {
        for child in node.children() {
            if child.is_text() {
                self.push_text(child.text().unwrap_or_default(), state, line)?;
            } else if child.is_element() {
                self.inline(child, state, ctx, line)?;
            }
        }
        Ok(())
    }

    fn inline(
        &mut self,
        node: XNode<'a>,
        state: &TextState,
        ctx: &Ctx,
        line: &mut Line,
    ) -> Result<()> {
        match kind(node) {
            (Ns::Text, "span") => match attr(node, TEXT, "style-name") {
                Some(name) => {
                    let mut inner = state.clone();
                    self.styles.apply_text_style(ctx.scope, name, &mut inner);
                    if inner.effects_dropped && !state.effects_dropped {
                        self.note(&notes::TEXT_EFFECTS_DROPPED);
                    }
                    self.inlines(node, &inner, ctx, line)
                }
                None => self.inlines(node, state, ctx, line),
            },
            (Ns::Text, "s") => {
                let count = attr(node, TEXT, "c")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1usize);
                self.spend_text(count)?;
                if !state.hidden {
                    line.push_run(" ".repeat(count), &state.style);
                    line.skip_space = false;
                }
                Ok(())
            }
            (Ns::Text, "tab") => {
                self.push_unless_hidden(Inline::Tab, state, line);
                Ok(())
            }
            (Ns::Text, "line-break") => {
                self.push_unless_hidden(Inline::LineBreak, state, line);
                Ok(())
            }
            (Ns::Text, "a") => self.link(node, state, ctx, line),
            (Ns::Text, "note") => self.footnote(node, state, ctx, line),
            (Ns::Office, "annotation") => {
                self.note(&notes::COMMENTS_OMITTED);
                Ok(())
            }
            (Ns::Text, "page-number") => self.page_number(node, state, ctx, line),
            (Ns::Text, "page-count" | "date" | "time" | "file-name") => {
                if !attr_is(node, TEXT, "fixed", "true") {
                    self.note(&notes::VOLATILE_FIELDS);
                }
                self.inlines(node, state, ctx, line)
            }
            // The name of every sheet is already written above its table.
            (Ns::Text, "sheet-name") if self.format == SourceFormat::Ods => Ok(()),
            (Ns::Text, "hidden-paragraph") => {
                line.hide_paragraph |= attr_is(node, TEXT, "is-hidden", "true");
                Ok(())
            }
            (Ns::Text, "script") => {
                self.note(&notes::MACROS_IGNORED);
                Ok(())
            }
            (Ns::Text, "number") if line.labelled => Ok(()),
            (Ns::Text, "ruby") => self.ruby(node, state, ctx, line),
            (Ns::Draw | Ns::Dr3d, _) => self.drawing(node, ctx, line),
            (
                Ns::Text,
                "bookmark"
                | "bookmark-start"
                | "bookmark-end"
                | "reference-mark"
                | "reference-mark-start"
                | "reference-mark-end"
                | "change"
                | "change-start"
                | "change-end"
                | "soft-page-break"
                | "toc-mark"
                | "toc-mark-start"
                | "toc-mark-end"
                | "user-index-mark"
                | "user-index-mark-start"
                | "user-index-mark-end"
                | "alphabetical-index-mark"
                | "alphabetical-index-mark-start"
                | "alphabetical-index-mark-end"
                | "page-variable-set",
            )
            | (Ns::Office, "annotation-end" | "event-listeners") => Ok(()),
            // Every other text field shows its stored result, like the source application does.
            (Ns::Text | Ns::Loext, _) => {
                if is_hidden_by_field(node) {
                    if !raw_text(node).trim().is_empty() {
                        self.note(&notes::HIDDEN_TEXT_OMITTED);
                    }
                    return Ok(());
                }
                self.inlines(node, state, ctx, line)
            }
            (_, name) => {
                let text = raw_text(node);
                if text.trim().is_empty() {
                    self.note(&notes::UNSUPPORTED_ELEMENT_EMPTY);
                    return Ok(());
                }
                self.spend_text(text.len())?;
                self.note(&notes::UNSUPPORTED_ELEMENT);
                line.push_mark(Inline::Unsupported(UnsupportedElement {
                    source_tag: name.to_string(),
                    reason: "unknown OpenDocument element".to_string(),
                    fallback_text: Some(text),
                }));
                Ok(())
            }
        }
    }

    fn push_unless_hidden(&mut self, inline: Inline, state: &TextState, line: &mut Line) {
        if !state.hidden {
            line.push_mark(inline);
        }
    }

    fn push_text(&mut self, raw: &str, state: &TextState, line: &mut Line) -> Result<()> {
        if state.hidden {
            if !raw.trim().is_empty() {
                self.note(&notes::HIDDEN_TEXT_OMITTED);
            }
            return Ok(());
        }
        let mut text = String::with_capacity(raw.len());
        for c in raw.chars() {
            if matches!(c, ' ' | '\t' | '\n' | '\r') {
                if !line.skip_space {
                    text.push(' ');
                    line.skip_space = true;
                }
            } else {
                text.push(c);
                line.skip_space = false;
            }
        }
        if state.case != CaseTransform::None {
            let turkic = state.turkic.unwrap_or(self.turkish_document);
            text = change_case(&text, state.case, turkic, line.last_char);
        }
        if state.script != Script::Normal && !text.trim().is_empty() {
            match unicode_script(&text, state.script) {
                Some(mapped) => text = mapped,
                None => self.note(&notes::SCRIPT_FLATTENED),
            }
        }
        self.spend_text(text.len())?;
        line.push_run(text, &state.style);
        Ok(())
    }

    fn link(
        &mut self,
        node: XNode<'a>,
        state: &TextState,
        ctx: &Ctx,
        line: &mut Line,
    ) -> Result<()> {
        let mut inner = state.clone();
        if let Some(name) = attr(node, TEXT, "style-name") {
            self.styles.apply_text_style(ctx.scope, name, &mut inner);
        }
        let before = std::mem::take(&mut line.inlines);
        self.inlines(node, &inner, ctx, line)?;
        let linked = std::mem::replace(&mut line.inlines, before);
        if linked.is_empty() {
            return Ok(());
        }

        let target = attr(node, XLINK, "href").unwrap_or_default().trim();
        let lower = target.to_ascii_lowercase();
        let is_web = ["http://", "https://", "mailto:"]
            .iter()
            .any(|scheme| lower.starts_with(scheme));
        if !is_web {
            self.note(if target.starts_with('#') {
                &notes::INTERNAL_LINKS
            } else {
                &notes::LINK_TARGET_DROPPED
            });
            line.inlines.extend(linked);
            return Ok(());
        }
        let mut runs = Vec::new();
        let flush = |runs: &mut Vec<TextRun>, out: &mut Vec<Inline>| {
            if !runs.is_empty() {
                out.push(Inline::Hyperlink(Hyperlink {
                    target: target.to_string(),
                    runs: std::mem::take(runs),
                }));
            }
        };
        for inline in linked {
            match inline {
                Inline::TextRun(run) => runs.push(run),
                other => {
                    flush(&mut runs, &mut line.inlines);
                    line.inlines.push(other);
                }
            }
        }
        flush(&mut runs, &mut line.inlines);
        Ok(())
    }

    fn ruby(
        &mut self,
        node: XNode<'a>,
        state: &TextState,
        ctx: &Ctx,
        line: &mut Line,
    ) -> Result<()> {
        if let Some(base) = child(node, TEXT, "ruby-base") {
            self.inlines(base, state, ctx, line)?;
        }
        let reading = child(node, TEXT, "ruby-text").map(raw_text);
        if let Some(reading) = reading.filter(|r| !r.trim().is_empty()) {
            self.push_text(&format!(" ({})", reading.trim()), state, line)?;
        }
        Ok(())
    }

    fn page_number(
        &mut self,
        node: XNode<'a>,
        state: &TextState,
        ctx: &Ctx,
        line: &mut Line,
    ) -> Result<()> {
        match ctx.place {
            Place::Footer if ctx.table_depth == 0 => {
                line.page_field = true;
                line.push_mark(page_field(difference(&line.base, &state.style)));
                Ok(())
            }
            Place::Header | Place::Footer => {
                self.page_number_elsewhere = true;
                Ok(())
            }
            _ => {
                self.note(&notes::VOLATILE_FIELDS);
                self.inlines(node, state, ctx, line)
            }
        }
    }

    fn footnote(
        &mut self,
        node: XNode<'a>,
        state: &TextState,
        ctx: &Ctx,
        line: &mut Line,
    ) -> Result<()> {
        if state.hidden {
            self.note(&notes::HIDDEN_TEXT_OMITTED);
            return Ok(());
        }
        let is_endnote = attr_is(node, TEXT, "note-class", "endnote");
        self.note_count += 1;
        let citation = child(node, TEXT, "note-citation")
            .map(|c| {
                attr(c, TEXT, "label")
                    .map_or_else(|| raw_text(c), ToString::to_string)
                    .trim()
                    .to_string()
            })
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| self.note_count.to_string());
        // Brackets keep the mark apart from the text: "madde 5" with note 1 must not read "51".
        let marker = format!("[{citation}]");
        self.spend_text(marker.len() * 2)?;
        line.push_run(marker.clone(), &state.style);
        line.skip_space = false;

        let mut blocks = Vec::new();
        if let Some(body) = child(node, TEXT, "note-body") {
            let note_ctx = Ctx {
                scope: ctx.scope,
                place: Place::Note,
                table_depth: 0,
                cell: None,
            };
            self.container(body, &note_ctx, &mut blocks)?;
        }
        let mark = Inline::TextRun(TextRun::plain(format!("{marker} ")));
        match blocks.first_mut() {
            Some(Block::Paragraph(p)) => p.inlines.insert(0, mark),
            _ => blocks.insert(
                0,
                Block::Paragraph(Paragraph {
                    inlines: vec![mark],
                    ..Paragraph::from_text("")
                }),
            ),
        }
        if is_endnote {
            self.note(&notes::ENDNOTES_APPENDED);
            self.endnotes.append(&mut blocks);
        } else {
            self.note(&notes::FOOTNOTES_APPENDED);
            self.footnotes.append(&mut blocks);
        }
        Ok(())
    }

    fn list(
        &mut self,
        node: XNode<'a>,
        ctx: &Ctx,
        parent: Option<ListPosition<'a>>,
        out: &mut Vec<Block>,
    ) -> Result<()> {
        let style_name = attr(node, TEXT, "style-name");
        let own_style = style_name.and_then(|name| self.styles.list_style(ctx.scope, name));
        let id = attr(node, XML, "id");
        let position = match parent {
            Some(parent) => {
                let level = (parent.level + 1).min(MAX_LIST_LEVEL);
                if self.lists.paragraphs(parent.run) > parent.opened_at
                    && !attr_is(node, TEXT, "continue-numbering", "true")
                {
                    self.lists.restart_from(parent.run, level);
                }
                self.lists.remember(id, parent.run);
                ListPosition {
                    style: own_style.or(parent.style),
                    level,
                    ..parent
                }
            }
            None => {
                let continued = match attr(node, TEXT, "continue-list") {
                    Some(earlier) => self.lists.by_id(earlier),
                    None if attr_is(node, TEXT, "continue-numbering", "true") => {
                        self.lists.previous(style_name)
                    }
                    None => None,
                };
                let run = continued.unwrap_or_else(|| self.lists.start(style_name, None));
                self.lists.remember(id, run);
                ListPosition {
                    style: own_style,
                    level: 1,
                    run,
                    opened_at: self.lists.paragraphs(run),
                    native: continued.is_none() && self.is_native_numbering(node, own_style),
                }
            }
        };
        for item in elements(node) {
            let numbered = match kind(item) {
                (Ns::Text, "list-item") => true,
                (Ns::Text, "list-header") => false,
                _ => continue,
            };
            let mut entry = ListEntry {
                position,
                numbered,
                restart: attr(item, TEXT, "start-value").and_then(|v| v.parse().ok()),
            };
            if let Some(style) = attr(item, TEXT, "style-override")
                .and_then(|name| self.styles.list_style(ctx.scope, name))
            {
                entry.position.style = Some(style);
            }
            for content in elements(item) {
                match kind(content) {
                    (Ns::Text, "p" | "h") => {
                        self.paragraph(content, ctx, Some(entry), out)?;
                        entry.numbered = false;
                    }
                    (Ns::Text, "list") => self.list(content, ctx, Some(entry.position), out)?,
                    _ => self.block(content, ctx, out)?,
                }
            }
        }
        Ok(())
    }

    /// UYAP v5.4.20 counts all levels of a list together and cannot continue, restart or skip
    /// numbers. Only a flat `1. 2. 3.` list is therefore safe to number natively.
    fn is_native_numbering(&self, list: XNode<'a>, style: Option<XNode<'a>>) -> bool {
        !self.continued_lists.contains(&list.id())
            && LevelStyle::find(style, 1).is_plain_decimal()
            && elements(list).all(|item| {
                kind(item) == (Ns::Text, "list-item")
                    && attr(item, TEXT, "start-value").is_none()
                    && attr(item, TEXT, "style-override").is_none()
                    && elements(item).count() == 1
                    && elements(item).all(|p| kind(p) == (Ns::Text, "p"))
            })
    }

    fn numbered_paragraph(
        &mut self,
        node: XNode<'a>,
        ctx: &Ctx,
        out: &mut Vec<Block>,
    ) -> Result<()> {
        let style_name = attr(node, TEXT, "style-name");
        // A separate prefix keeps these ids apart from `xml:id` values of ordinary lists.
        let id = attr(node, TEXT, "list-id").map(|id| format!("paragraphs:{id}"));
        let run = id
            .as_deref()
            .and_then(|id| self.lists.by_id(id))
            .unwrap_or_else(|| self.lists.start(style_name, id.as_deref()));
        let entry = ListEntry {
            position: ListPosition {
                style: style_name.and_then(|name| self.styles.list_style(ctx.scope, name)),
                level: attr_usize(node, TEXT, "level")
                    .unwrap_or(1)
                    .clamp(1, MAX_LIST_LEVEL),
                run,
                opened_at: self.lists.paragraphs(run),
                native: false,
            },
            numbered: true,
            restart: attr(node, TEXT, "start-value").and_then(|v| v.parse().ok()),
        };
        for content in elements(node) {
            match kind(content) {
                (Ns::Text, "p" | "h") => self.paragraph(content, ctx, Some(entry), out)?,
                _ => self.block(content, ctx, out)?,
            }
        }
        Ok(())
    }

    /// Writes the list or heading number and applies the indent of the list level.
    #[allow(clippy::too_many_arguments)]
    fn label(
        &mut self,
        node: XNode<'a>,
        ctx: &Ctx,
        entry: Option<ListEntry<'a>>,
        style: &Resolved,
        state: &TextState,
        layout: &mut ParagraphStyle,
        line: &mut Line,
    ) -> Result<()> {
        let (level_style, label) = if let Some(entry) = entry {
            let position = entry.position;
            let level_style = LevelStyle::find(position.style, position.level);
            apply_indent(layout, level_style.indent(), style.own_indent);
            if !entry.numbered {
                self.lists.pass(position.run, position.level);
                if layout.first_line_indent_pt.is_some_and(|v| v < 0.0) {
                    layout.first_line_indent_pt = None;
                }
                return Ok(());
            }
            self.lists
                .advance(position.run, position.level, entry.restart, &level_style);
            let native = match level_style.bullet() {
                Some(bullet) => native_bullet(bullet).map(|marker| (ListKind::Bulleted, marker)),
                None if position.native => {
                    Some((ListKind::Numbered, level_style.native_number_type()))
                }
                None => None,
            };
            if let Some((kind, marker)) = native {
                layout.list = Some(ListItem {
                    kind,
                    level: (position.level - 1) as u8,
                    list_id: (position.run + 1).to_string(),
                    marker_style: Some(marker.to_string()),
                });
                // UYAP draws the marker to the left of the indent by itself.
                layout.first_line_indent_pt = None;
                line.labelled = true;
                return Ok(());
            }
            match level_style.bullet() {
                Some(bullet) => (level_style, bullet.to_string()),
                None => {
                    let label = self
                        .lists
                        .label(position.run, position.level, position.style);
                    if label.unknown_format {
                        self.note(&notes::LIST_FORMAT_UNKNOWN);
                    }
                    (level_style, label.text)
                }
            }
        } else {
            let Some(level) = outline_level(node, style) else {
                return Ok(());
            };
            let Some(outline) = self.styles.outline_style() else {
                return Ok(());
            };
            let restart = attr(node, TEXT, "start-value")
                .filter(|_| attr_is(node, TEXT, "restart-numbering", "true"))
                .and_then(|v| v.parse().ok());
            let label = self.lists.outline_label(outline, level, restart);
            if label.unknown_format {
                self.note(&notes::LIST_FORMAT_UNKNOWN);
            }
            let level_style = LevelStyle::find(Some(outline), level);
            if !label.text.is_empty() {
                apply_indent(layout, level_style.indent(), style.own_indent);
            }
            (level_style, label.text)
        };

        line.labelled = true;
        if label.is_empty() || state.hidden {
            return Ok(());
        }
        self.note(&notes::LIST_LABELS_AS_TEXT);
        self.spend_text(label.len())?;
        let mut label_state = state.clone();
        if let Some(name) = level_style
            .text_style()
            .filter(|_| level_style.bullet().is_none())
        {
            self.styles
                .apply_text_style(ctx.scope, name, &mut label_state);
        }
        line.push_run(label, &label_state.style);
        match level_style.indent().gap {
            LabelGap::Tab => {
                line.push_mark(Inline::Tab);
                if layout.first_line_indent_pt.is_some_and(|v| v < 0.0) {
                    // Position 0 is the paragraph indent, where the text after the number starts.
                    layout.tabs.insert(
                        0,
                        TabStop {
                            position_pt: if self.tabs_relative_to_indent {
                                0.0
                            } else {
                                layout.left_indent_pt.unwrap_or(0.0)
                            },
                            alignment: TabAlignment::Left,
                            leader: TabLeader::None,
                        },
                    );
                }
            }
            LabelGap::Space => line.push_run(" ".to_string(), &state.style),
            LabelGap::None => {}
        }
        line.skip_space = true;
        Ok(())
    }
}

fn apply_indent(layout: &mut ParagraphStyle, indent: LevelIndent, own_indent: bool) {
    if indent.adds_to_paragraph {
        let own = layout.left_indent_pt.unwrap_or(0.0);
        layout.left_indent_pt = indent.left_pt.map(|v| v + own).or(layout.left_indent_pt);
        layout.first_line_indent_pt = indent.first_line_pt.filter(|v| *v != 0.0);
    } else if !own_indent {
        layout.left_indent_pt = indent.left_pt.or(layout.left_indent_pt);
        layout.first_line_indent_pt = indent
            .first_line_pt
            .or(layout.first_line_indent_pt)
            .filter(|v| *v != 0.0);
    }
}

pub(super) fn page_field(style: TextStyle) -> Inline {
    Inline::Field(FieldElement {
        name: "PAGE".to_string(),
        field_type: Some("page_number".to_string()),
        group_name: None,
        display_text: String::new(),
        style,
    })
}

fn change_case(
    text: &str,
    case: CaseTransform,
    turkic: bool,
    mut previous: Option<char>,
) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let upper = match case {
            CaseTransform::Upper => true,
            CaseTransform::Capitalize => !previous.is_some_and(char::is_alphanumeric),
            CaseTransform::Lower | CaseTransform::None => false,
        };
        previous = Some(c);
        match (case, c) {
            _ if upper && turkic && c == 'i' => out.push('İ'),
            _ if upper => out.extend(c.to_uppercase()),
            (CaseTransform::Lower, 'I') if turkic => out.push('ı'),
            // The default mapping of 'İ' adds a combining dot that UYAP would show separately.
            (CaseTransform::Lower, 'İ') => out.push('i'),
            (CaseTransform::Lower, _) => out.extend(c.to_lowercase()),
            _ => out.push(c),
        }
    }
    out
}

/// Writes raised or lowered digits with their own Unicode characters, because UDF text has one
/// height and "10²" must never turn into "102".
fn unicode_script(text: &str, script: Script) -> Option<String> {
    text.chars()
        .map(|c| {
            if c == ' ' {
                return Some(c);
            }
            let (from, to) = match script {
                Script::Super => ("0123456789+-−=()n", "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁻⁼⁽⁾ⁿ"),
                Script::Sub => ("0123456789+-−=()", "₀₁₂₃₄₅₆₇₈₉₊₋₋₌₍₎"),
                Script::Normal => return Some(c),
            };
            let index = from.chars().position(|f| f == c)?;
            to.chars().nth(index)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_changes_follow_turkish_rules() {
        let upper = |t: &str, turkic| change_case(t, CaseTransform::Upper, turkic, None);
        assert_eq!(upper("istanbul ılık iş", true), "İSTANBUL ILIK İŞ");
        assert_eq!(upper("title", false), "TITLE");
        assert_eq!(
            change_case("İSTANBUL ILIK", CaseTransform::Lower, true, None),
            "istanbul ılık"
        );
        assert_eq!(
            change_case("ilk iş günü", CaseTransform::Capitalize, true, None),
            "İlk İş Günü"
        );
    }

    #[test]
    fn raised_digits_stay_distinguishable() {
        assert_eq!(unicode_script("2", Script::Super).as_deref(), Some("²"));
        assert_eq!(unicode_script("-12", Script::Super).as_deref(), Some("⁻¹²"));
        assert_eq!(unicode_script("2", Script::Sub).as_deref(), Some("₂"));
        assert_eq!(unicode_script("nd", Script::Super), None);
    }
}
