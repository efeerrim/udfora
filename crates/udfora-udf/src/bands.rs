//! Fits headers and footers into what UYAP Document Editor v5.4.20 shows.
//!
//! Verified in the editor: only the last `<header>` and the last `<footer>` of a file appear, each
//! from its `startPage` on. The page number is an attribute, not text. It is drawn centred on the
//! last line of the band, over whatever text is there, and only a prefix ("Sayfa ") can be added.

use udfora_document::{
    Block, FieldElement, HeaderFooterSection, Inline, Paragraph, TextAlignment, TextRun, TextStyle,
};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PageNumber {
    pub prefix: String,
    pub style: TextStyle,
}

/// The one header or footer that is written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Band {
    pub start_page: u32,
    pub blocks: Vec<Block>,
    pub page_number: Option<PageNumber>,
}

#[derive(Debug, Default)]
pub(crate) struct BandPlan {
    pub band: Option<Band>,
    /// First-page header content that opens the document body instead.
    pub leading_body: Vec<Block>,
    /// Different headers or footers had to be joined into one.
    pub merged: bool,
    /// "/ 5" after the page number was left out.
    pub total_dropped: bool,
    /// The page number moved to the centred last line.
    pub number_moved: bool,
}

/// Whether the field shows the current page number.
pub fn is_page_number_field(field: &FieldElement) -> bool {
    field.name.trim().eq_ignore_ascii_case("PAGE")
}

/// Whether the field shows the number of pages of the document or section.
pub fn is_page_total_field(field: &FieldElement) -> bool {
    let name = field.name.trim();
    name.eq_ignore_ascii_case("NUMPAGES") || name.eq_ignore_ascii_case("SECTIONPAGES")
}

/// Length of the leading `PAGE`, `PAGE / NUMPAGES` or `PAGE of NUMPAGES` in `inlines`, which must
/// start with a page number field. Longer texts between the two numbers are not part of it.
fn page_count_phrase(inlines: &[Inline]) -> usize {
    let total = inlines
        .iter()
        .position(|i| matches!(i, Inline::Field(f) if is_page_total_field(f)));
    let Some(total) = total else {
        return 1;
    };
    let mut between = String::new();
    for inline in &inlines[1..total] {
        match inline {
            Inline::TextRun(run) => between.push_str(&run.text),
            _ => return 1,
        }
    }
    let one_word = between.split_whitespace().count() <= 1;
    if one_word && between.chars().count() <= 16 && !between.contains(char::is_numeric) {
        total + 1
    } else {
        1
    }
}

/// The blocks without page numbers, page counts and the words that join the two. UYAP keeps the
/// number outside of the text and has no page count.
pub fn without_page_numbers(blocks: &[Block]) -> Vec<Block> {
    let mut blocks = blocks.to_vec();
    remove_page_numbers(&mut blocks);
    blocks
}

fn remove_page_numbers(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                while let Some(at) = p
                    .inlines
                    .iter()
                    .position(|i| matches!(i, Inline::Field(f) if is_page_number_field(f)))
                {
                    let end = at + page_count_phrase(&p.inlines[at..]);
                    p.inlines.drain(at..end);
                }
                p.inlines
                    .retain(|i| !matches!(i, Inline::Field(f) if is_page_total_field(f)));
            }
            Block::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    remove_page_numbers(&mut cell.blocks);
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn plan_band(sections: &[HeaderFooterSection], can_lead_body: bool) -> BandPlan {
    let mut plan = BandPlan::default();
    let mut distinct: Vec<&HeaderFooterSection> = Vec::new();
    for section in sections.iter().filter(|s| has_content(&s.blocks)) {
        if let Some(same) = distinct.iter_mut().find(|s| s.blocks == section.blocks) {
            if section.start_page < same.start_page {
                *same = section;
            }
        } else {
            distinct.push(section);
        }
    }
    let Some(first) = distinct.first() else {
        return plan;
    };
    let mut start_page = first.start_page;
    let mut blocks;
    let first_page = distinct.iter().position(|s| s.start_page <= 1);
    match (distinct.as_slice(), first_page) {
        ([a, b], Some(index)) if can_lead_body && a.start_page.max(b.start_page) == 2 => {
            let (opening, running) = if index == 0 { (a, b) } else { (b, a) };
            plan.leading_body = opening.blocks.clone();
            write_first_page_number(&mut plan.leading_body);
            blocks = running.blocks.clone();
            start_page = running.start_page;
        }
        _ => {
            plan.merged = distinct.len() > 1;
            blocks = Vec::new();
            for section in distinct {
                start_page = start_page.min(section.start_page);
                blocks.extend(section.blocks.iter().cloned());
            }
        }
    }

    let mut number = None;
    take_page_number(&mut blocks, &mut number, &mut plan);
    if number.is_some() {
        // The number needs a line of its own, otherwise it is drawn over the last text line.
        blocks.push(Block::Paragraph(Paragraph::default()));
    }
    plan.band = Some(Band {
        start_page,
        blocks,
        page_number: number,
    });
    plan
}

fn has_content(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Paragraph(p) => p.inlines.iter().any(|inline| match inline {
            Inline::TextRun(run) => !run.text.trim().is_empty(),
            Inline::Hyperlink(link) => link.runs.iter().any(|run| !run.text.trim().is_empty()),
            Inline::Field(field) => {
                is_page_number_field(field) || !field.display_text.trim().is_empty()
            }
            Inline::Image(_) | Inline::Unsupported(_) => true,
            Inline::Tab | Inline::LineBreak => false,
        }),
        Block::Table(_) | Block::Unsupported(_) => true,
        Block::PageBreak | Block::SectionBreak(_) => false,
    })
}

/// Moves the first page number out of the text and removes every further one.
fn take_page_number(blocks: &mut Vec<Block>, number: &mut Option<PageNumber>, plan: &mut BandPlan) {
    let mut index = 0;
    while index < blocks.len() {
        let mut drop_paragraph = false;
        match &mut blocks[index] {
            Block::Paragraph(p) => {
                if take_from_paragraph(p, number, plan) {
                    drop_paragraph = p.plain_text().trim().is_empty()
                        && !p
                            .inlines
                            .iter()
                            .any(|i| matches!(i, Inline::Image(_) | Inline::Unsupported(_)));
                }
            }
            Block::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    take_page_number(&mut cell.blocks, number, plan);
                }
            }
            _ => {}
        }
        if drop_paragraph {
            blocks.remove(index);
        } else {
            index += 1;
        }
    }
}

fn take_from_paragraph(
    p: &mut Paragraph,
    number: &mut Option<PageNumber>,
    plan: &mut BandPlan,
) -> bool {
    let mut found = false;
    while let Some(at) = p
        .inlines
        .iter()
        .position(|i| matches!(i, Inline::Field(f) if is_page_number_field(f)))
    {
        found = true;
        let ends_part = |i: &Inline| !matches!(i, Inline::TextRun(_) | Inline::Field(_));
        let start = p.inlines[..at]
            .iter()
            .rposition(ends_part)
            .map_or(0, |i| i + 1);
        let end = p.inlines[at..]
            .iter()
            .position(ends_part)
            .map_or(p.inlines.len(), |i| at + i);
        let part: Vec<Inline> = p.inlines.drain(start..end).collect();
        let (before, after) = part.split_at(at - start);

        let phrase = page_count_phrase(after);
        plan.total_dropped |= phrase > 1;
        let after_text: String = after[phrase..]
            .iter()
            .filter_map(|inline| match inline {
                Inline::Field(f) if is_page_total_field(f) => {
                    plan.total_dropped = true;
                    None
                }
                Inline::Field(f) if !is_page_number_field(f) => Some(f.display_text.as_str()),
                Inline::TextRun(run) => Some(run.text.as_str()),
                _ => None,
            })
            .collect();
        let mut kept: Vec<Inline> = Vec::new();
        if number.is_none() {
            let Inline::Field(field) = &after[0] else {
                break;
            };
            plan.number_moved |=
                start > 0 || p.style.alignment.unwrap_or_default() != TextAlignment::Center;
            *number = Some(PageNumber {
                prefix: inline_text(before),
                style: p.default_text_style.merge_over(&field.style),
            });
        } else {
            kept.extend(before.iter().cloned());
        }
        if after_text.chars().any(char::is_alphanumeric) {
            kept.push(Inline::TextRun(TextRun::plain(after_text)));
        }
        p.inlines.splice(start..start, kept);
    }
    found
}

fn inline_text(inlines: &[Inline]) -> String {
    inlines
        .iter()
        .map(|inline| match inline {
            Inline::TextRun(run) => run.text.as_str(),
            Inline::Field(field) => field.display_text.as_str(),
            _ => "",
        })
        .collect()
}

/// Content that only appears on page 1 can carry its page number as plain text.
fn write_first_page_number(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                for inline in &mut p.inlines {
                    if let Inline::Field(field) = inline
                        && is_page_number_field(field)
                    {
                        *inline = Inline::TextRun(TextRun {
                            text: "1".to_string(),
                            style: field.style.clone(),
                        });
                    }
                }
            }
            Block::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    write_first_page_number(&mut cell.blocks);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use udfora_document::HeaderFooterKind;

    fn field(name: &str, text: &str) -> Inline {
        Inline::Field(FieldElement {
            name: name.to_string(),
            field_type: None,
            group_name: None,
            display_text: text.to_string(),
            style: TextStyle::default(),
        })
    }

    fn text(value: &str) -> Inline {
        Inline::TextRun(TextRun::plain(value))
    }

    fn section(start_page: u32, inlines: Vec<Inline>) -> HeaderFooterSection {
        HeaderFooterSection {
            kind: HeaderFooterKind::Footer,
            start_page,
            blocks: vec![Block::Paragraph(Paragraph {
                inlines,
                ..Paragraph::default()
            })],
        }
    }

    fn all_text(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p.plain_text()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn page_number_gets_its_prefix_and_its_own_line() {
        let footer = section(
            1,
            vec![
                text("Av. Ayşe Örnek"),
                Inline::Tab,
                text("Sayfa "),
                field("PAGE", ""),
                text(" / "),
                field("NUMPAGES", "5"),
            ],
        );
        let plan = plan_band(&[footer], false);
        let band = plan.band.unwrap();
        assert_eq!(band.page_number.unwrap().prefix, "Sayfa ");
        assert_eq!(all_text(&band.blocks), ["Av. Ayşe Örnek\t", ""]);
        assert!(plan.total_dropped && plan.number_moved);
    }

    #[test]
    fn a_page_count_field_is_not_a_page_number() {
        let plan = plan_band(
            &[section(1, vec![text("Toplam "), field("NUMPAGES", "5")])],
            false,
        );
        let band = plan.band.unwrap();
        assert_eq!(band.page_number, None);
        assert_eq!(all_text(&band.blocks), ["Toplam 5"]);
    }

    #[test]
    fn the_word_before_the_page_count_leaves_with_it() {
        let plan = plan_band(
            &[section(
                1,
                vec![
                    text("Page "),
                    field("PAGE", ""),
                    text(" of "),
                    field("NUMPAGES", "9"),
                    text(" Gizli"),
                ],
            )],
            false,
        );
        assert_eq!(all_text(&plan.band.unwrap().blocks), [" Gizli", ""]);

        let plan = plan_band(
            &[section(
                1,
                vec![
                    field("PAGE", ""),
                    text(" Dosya No 2024/55 "),
                    field("NUMPAGES", "9"),
                ],
            )],
            false,
        );
        assert_eq!(
            all_text(&plan.band.unwrap().blocks),
            [" Dosya No 2024/55 ", ""]
        );
    }

    #[test]
    fn words_after_the_page_number_are_kept() {
        let plan = plan_band(
            &[section(
                1,
                vec![field("PAGE", ""), text(". sayfa, gizlidir")],
            )],
            false,
        );
        assert_eq!(
            all_text(&plan.band.unwrap().blocks),
            [". sayfa, gizlidir", ""]
        );
    }

    #[test]
    fn first_page_header_opens_the_body_and_other_variants_are_joined() {
        let first = section(1, vec![text("İlk sayfa "), field("PAGE", "7")]);
        let running = section(2, vec![text("Devam")]);
        let plan = plan_band(&[first.clone(), running.clone()], true);
        assert_eq!(all_text(&plan.leading_body), ["İlk sayfa 1"]);
        assert_eq!(plan.band.unwrap().start_page, 2);
        assert!(!plan.merged);

        let plan = plan_band(&[first, running], false);
        let band = plan.band.unwrap();
        assert_eq!(band.page_number.unwrap().prefix, "İlk sayfa ");
        assert_eq!(all_text(&band.blocks), ["Devam", ""]);
        assert!(plan.merged);
    }

    #[test]
    fn identical_and_empty_variants_need_no_joining() {
        let same = section(1, vec![text("T.C.")]);
        let empty = section(2, vec![text("  ")]);
        let plan = plan_band(&[same.clone(), empty, same], false);
        assert_eq!(all_text(&plan.band.unwrap().blocks), ["T.C."]);
        assert!(!plan.merged);
    }
}
