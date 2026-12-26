//! Style sheet parsing and selector matching.
//!
//! Supports what document-like pages use: element, class, id and simple attribute selectors,
//! descendant and child combinators, `:link`, and `::before`/`::after`. Rules with other
//! selectors are counted and reported, never guessed at.

use std::collections::HashMap;
use std::rc::Rc;

use udfora_core::{CoreError, SecurityLimits};

use super::dom::{Dom, Element, Namespace, NodeId};
use super::report::{self, Report};
use crate::error::Result;

/// Upper bound on selector steps for one document; keeps "every rule times every element" finite.
const MATCH_BUDGET: u64 = 50_000_000;
const MAX_NESTED_BLOCKS: usize = 16;
const MAX_SELECTOR_BYTES: usize = 4096;
/// Class lists beyond this length are cut; matching cost must not depend on attribute size.
const MAX_CLASS_BYTES: usize = 4096;

#[derive(Debug, Clone)]
pub(super) struct Declaration {
    pub(super) name: String,
    pub(super) value: String,
    pub(super) important: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pseudo {
    None,
    Before,
    After,
}

#[derive(Default)]
struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    attrs: Vec<(String, Option<String>)>,
    link: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Combinator {
    Descendant,
    Child,
}

struct Selector {
    /// Compounds from right to left; each combinator links to the next entry.
    compounds: Vec<(Compound, Combinator)>,
    specificity: u32,
    pseudo: Pseudo,
}

struct Rule {
    selector: Selector,
    declarations: Rc<[Declaration]>,
}

/// One `@page` block: its name (empty for the default page) and declarations.
pub(super) struct PageRule {
    pub(super) name: String,
    pub(super) declarations: Vec<Declaration>,
}

#[derive(Default)]
pub(super) struct Stylesheet {
    rules: Vec<Rule>,
    by_id: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_tag: HashMap<String, Vec<usize>>,
    universal: Vec<usize>,
    pub(super) pages: Vec<PageRule>,
}

impl Stylesheet {
    /// Adds the rules of one `<style>` block that starts at `line`.
    pub(super) fn add(
        &mut self,
        css: &str,
        line: u32,
        limits: &SecurityLimits,
        report: &mut Report,
    ) -> Result<()> {
        let css = strip_comments(css);
        self.add_block(&css, line, 0, limits, report)
    }

    fn add_block(
        &mut self,
        css: &str,
        line: u32,
        depth: usize,
        limits: &SecurityLimits,
        report: &mut Report,
    ) -> Result<()> {
        let mut rest = css;
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ';');
            if let Some(tail) = rest
                .strip_prefix("<!--")
                .or_else(|| rest.strip_prefix("-->"))
                .or_else(|| rest.strip_prefix('}'))
            {
                rest = tail;
                continue;
            }
            if rest.is_empty() {
                return Ok(());
            }
            let is_at_rule = rest.starts_with('@');
            let end = find_top_level(rest, |b| b == b'{' || (is_at_rule && b == b';'));
            let Some(end) = end else {
                return Ok(());
            };
            let prelude = rest[..end].trim();
            if rest.as_bytes()[end] == b';' {
                if starts_with(prelude, "@import") {
                    report.add(report::EXTERNAL_STYLE_IGNORED, line);
                }
                rest = &rest[end + 1..];
                continue;
            }
            let body_start = end + 1;
            let body_len = find_block_end(&rest[body_start..]);
            let body = &rest[body_start..body_start + body_len];
            rest = rest.get(body_start + body_len + 1..).unwrap_or_default();

            if is_at_rule {
                self.add_at_rule(prelude, body, line, depth, limits, report)?;
            } else {
                self.add_rules(prelude, body, line, limits, report)?;
            }
        }
    }

    fn add_at_rule(
        &mut self,
        prelude: &str,
        body: &str,
        line: u32,
        depth: usize,
        limits: &SecurityLimits,
        report: &mut Report,
    ) -> Result<()> {
        let prelude = prelude.to_ascii_lowercase();
        let (name, query) = prelude
            .split_once(|c: char| c.is_ascii_whitespace() || c == ':' || c == '(')
            .unwrap_or((&prelude, ""));
        match name {
            "@media" => {
                if !applies_to_print(query) {
                    if !query.contains("screen") || query.contains("print") {
                        report.add(report::CSS_RULE_IGNORED, line);
                    }
                } else if depth >= MAX_NESTED_BLOCKS {
                    return Err(CoreError::SecurityLimitExceeded(
                        "style sheet blocks are nested too deeply".to_string(),
                    )
                    .into());
                } else {
                    self.add_block(body, line, depth + 1, limits, report)?;
                }
            }
            "@page" => {
                let selector = prelude["@page".len()..].trim().to_string();
                let is_variant = selector.contains(':');
                let (outer, has_margin_boxes) = without_nested_blocks(body);
                let declarations = parse_declarations(&outer);
                let word_header = declarations.iter().any(|d| {
                    matches!(d.name.as_str(), "mso-header" | "mso-footer") && d.value != "none"
                });
                if is_variant || has_margin_boxes || word_header {
                    report.add(report::PAGE_HEADER_IGNORED, line);
                }
                if !is_variant {
                    self.pages.push(PageRule {
                        name: selector,
                        declarations,
                    });
                }
            }
            "@font-face" => {
                let loads_file = parse_declarations(body)
                    .iter()
                    .any(|d| d.name == "src" && contains_url(&d.value));
                if loads_file {
                    report.add(report::EXTERNAL_STYLE_IGNORED, line);
                }
            }
            "@list" | "@charset" | "@namespace" | "@keyframes" | "@-webkit-keyframes" => {}
            _ => report.add(report::CSS_RULE_IGNORED, line),
        }
        Ok(())
    }

    fn add_rules(
        &mut self,
        prelude: &str,
        body: &str,
        line: u32,
        limits: &SecurityLimits,
        report: &mut Report,
    ) -> Result<()> {
        let (body, has_nested) = without_nested_blocks(body);
        if has_nested {
            report.add(report::CSS_RULE_IGNORED, line);
        }
        let declarations: Rc<[Declaration]> = parse_declarations(&body).into();
        if declarations.is_empty() {
            return Ok(());
        }
        for text in split_top_level(prelude, b',') {
            let selector = match parse_selector(text) {
                Ok(selector) => selector,
                Err(SelectorIssue::NeverOnPaper) => continue,
                Err(SelectorIssue::Unsupported) => {
                    report.add(report::CSS_RULE_IGNORED, line);
                    continue;
                }
            };
            if self.rules.len() >= limits.max_xml_nodes {
                return Err(CoreError::SecurityLimitExceeded(
                    "style sheet has too many rules".to_string(),
                )
                .into());
            }
            let index = self.rules.len();
            let key = &selector.compounds[0].0;
            let bucket = if let Some(id) = &key.id {
                self.by_id.entry(id.clone()).or_default()
            } else if let Some(class) = key.classes.first() {
                self.by_class.entry(class.clone()).or_default()
            } else if let Some(tag) = &key.tag {
                self.by_tag.entry(tag.clone()).or_default()
            } else {
                &mut self.universal
            };
            bucket.push(index);
            self.rules.push(Rule {
                selector,
                declarations: Rc::clone(&declarations),
            });
        }
        Ok(())
    }
}

/// Work needed to compare one selector step with `element`.
fn compare_cost(element: &Element) -> u64 {
    let class_length = element.attr("class").map_or(0, str::len);
    1 + element.attrs().count() as u64 + class_length as u64 / 16
}

/// Finds the declarations that apply to an element, spending a fixed work budget per document.
pub(super) struct Matcher<'a> {
    sheet: &'a Stylesheet,
    dom: &'a Dom,
    budget: u64,
}

impl<'a> Matcher<'a> {
    pub(super) fn new(sheet: &'a Stylesheet, dom: &'a Dom) -> Self {
        Self {
            sheet,
            dom,
            budget: MATCH_BUDGET,
        }
    }

    /// Declaration blocks for `node` from lowest to highest priority.
    pub(super) fn matching(
        &mut self,
        node: NodeId,
        pseudo: Pseudo,
    ) -> Result<Vec<Rc<[Declaration]>>> {
        let Some(element) = self.dom.element(node) else {
            return Ok(Vec::new());
        };
        let sheet = self.sheet;
        let step_cost = compare_cost(element);
        let mut class_names: Vec<&str> = classes(element).collect();
        class_names.sort_unstable();
        class_names.dedup();
        let buckets = element
            .attr("id")
            .and_then(|id| sheet.by_id.get(id))
            .into_iter()
            .chain(class_names.iter().filter_map(|c| sheet.by_class.get(*c)))
            .chain(sheet.by_tag.get(&element.name))
            .chain(std::iter::once(&sheet.universal));

        let mut found: Vec<(u32, usize)> = Vec::new();
        for index in buckets.flatten() {
            let selector = &sheet.rules[*index].selector;
            self.spend(step_cost)?;
            if selector.pseudo == pseudo && self.matches(selector, node)? {
                self.spend(sheet.rules[*index].declarations.len() as u64)?;
                found.push((selector.specificity, *index));
            }
        }
        found.sort_unstable();
        found.dedup();
        Ok(found
            .into_iter()
            .map(|(_, index)| Rc::clone(&sheet.rules[index].declarations))
            .collect())
    }

    fn spend(&mut self, cost: u64) -> Result<()> {
        self.budget = self.budget.checked_sub(cost).ok_or_else(|| {
            CoreError::SecurityLimitExceeded("style sheet is too complex to apply".to_string())
        })?;
        Ok(())
    }

    /// Greedy right-to-left match. A child combinator after a descendant one may need to retry
    /// from a higher ancestor, so the position after the last descendant step is remembered.
    fn matches(&mut self, selector: &Selector, node: NodeId) -> Result<bool> {
        let compounds = &selector.compounds;
        if !self.compound_matches(&compounds[0].0, node) {
            return Ok(false);
        }
        let mut index = 0;
        let mut at = node;
        let mut retry: Option<(usize, NodeId)> = None;
        while index + 1 < compounds.len() {
            let combinator = compounds[index].1;
            let Some(parent) = self.dom.parent(at) else {
                return Ok(false);
            };
            self.spend(self.dom.element(parent).map_or(1, compare_cost))?;
            if combinator == Combinator::Descendant {
                retry = Some((index, parent));
            }
            at = parent;
            if self.compound_matches(&compounds[index + 1].0, parent) {
                index += 1;
            } else if combinator == Combinator::Child {
                let Some((retry_index, retry_at)) = retry else {
                    return Ok(false);
                };
                (index, at) = (retry_index, retry_at);
            }
        }
        Ok(true)
    }

    fn compound_matches(&self, compound: &Compound, node: NodeId) -> bool {
        let Some(element) = self.dom.element(node) else {
            return false;
        };
        compound.tag.as_ref().is_none_or(|t| *t == element.name)
            && compound
                .id
                .as_deref()
                .is_none_or(|id| element.attr("id") == Some(id))
            && compound
                .classes
                .iter()
                .all(|wanted| classes(element).any(|c| c == wanted))
            && compound
                .attrs
                .iter()
                .all(|(name, value)| match (element.attr(name), value) {
                    (Some(actual), Some(expected)) => actual.eq_ignore_ascii_case(expected),
                    (actual, None) => actual.is_some(),
                    (None, Some(_)) => false,
                })
            && (!compound.link || is_link(element))
    }
}

pub(super) fn is_link(element: &Element) -> bool {
    element.namespace == Namespace::Html
        && matches!(element.name.as_str(), "a" | "area")
        && element.has_attr("href")
}

fn classes(element: &Element) -> impl Iterator<Item = &str> {
    let value = element.attr("class").unwrap_or_default();
    value[..value.floor_char_boundary(MAX_CLASS_BYTES)].split_ascii_whitespace()
}

enum SelectorIssue {
    /// Depends on interaction (`:hover`), so it can never apply to a printed page.
    NeverOnPaper,
    Unsupported,
}

fn parse_selector(text: &str) -> std::result::Result<Selector, SelectorIssue> {
    use SelectorIssue::{NeverOnPaper, Unsupported};
    let text = text.trim();
    if text.len() > MAX_SELECTOR_BYTES {
        return Err(Unsupported);
    }
    let bytes = text.as_bytes();
    let mut compounds: Vec<(Compound, Combinator)> = Vec::new();
    let mut current = Compound::default();
    let mut has_part = false;
    let mut pseudo = Pseudo::None;
    let mut specificity = 0u32;
    let mut at = 0;
    while at < bytes.len() {
        if pseudo != Pseudo::None {
            return Err(Unsupported);
        }
        match bytes[at] {
            b'*' => {
                has_part = true;
                at += 1;
            }
            b'.' | b'#' => {
                let name = identifier(&text[at + 1..]).ok_or(Unsupported)?;
                if bytes[at] == b'.' {
                    current.classes.push(name.to_string());
                    specificity += 0x100;
                } else {
                    current.id = Some(name.to_string());
                    specificity += 0x1_0000;
                }
                has_part = true;
                at += 1 + name.len();
            }
            b'[' => {
                let len = text[at..].find(']').ok_or(Unsupported)?;
                let inner = &text[at + 1..at + len];
                let (name, value) = match inner.split_once('=') {
                    Some((name, value)) => (name, Some(value.trim().trim_matches(['"', '\'']))),
                    None => (inner, None),
                };
                let name = name.trim();
                if identifier(name) != Some(name) {
                    return Err(Unsupported);
                }
                current
                    .attrs
                    .push((name.to_ascii_lowercase(), value.map(str::to_string)));
                specificity += 0x100;
                has_part = true;
                at += len + 1;
            }
            b':' => {
                let start = at + 1 + usize::from(bytes.get(at + 1) == Some(&b':'));
                let name = identifier(&text[start..]).ok_or(Unsupported)?;
                match name.to_ascii_lowercase().as_str() {
                    "link" => current.link = true,
                    "root" => current.tag = Some("html".to_string()),
                    "before" => pseudo = Pseudo::Before,
                    "after" => pseudo = Pseudo::After,
                    "hover" | "active" | "focus" | "visited" | "focus-within" | "focus-visible"
                    | "target" | "selection" | "placeholder" => return Err(NeverOnPaper),
                    name if name.starts_with("-moz-") || name.starts_with("-webkit-") => {
                        return Err(NeverOnPaper);
                    }
                    _ => return Err(Unsupported),
                }
                specificity += 0x100;
                has_part = true;
                at = start + name.len();
            }
            b'>' | b' ' | b'\t' | b'\n' | b'\r' => {
                let len = text[at..]
                    .bytes()
                    .take_while(|b| b.is_ascii_whitespace() || *b == b'>')
                    .count();
                let combinator = if text[at..at + len].contains('>') {
                    Combinator::Child
                } else {
                    Combinator::Descendant
                };
                if !has_part {
                    return Err(Unsupported);
                }
                compounds.push((std::mem::take(&mut current), combinator));
                has_part = false;
                at += len;
            }
            _ => {
                let name = identifier(&text[at..]).ok_or(Unsupported)?;
                if has_part {
                    return Err(Unsupported);
                }
                current.tag = Some(name.to_ascii_lowercase());
                specificity += 1;
                has_part = true;
                at += name.len();
            }
        }
    }
    if !has_part {
        return Err(Unsupported);
    }
    // Stored right to left: each combinator moves to the compound on its right-hand side.
    let mut reversed = Vec::with_capacity(compounds.len() + 1);
    let mut right = current;
    while let Some((left, combinator)) = compounds.pop() {
        reversed.push((right, combinator));
        right = left;
    }
    reversed.push((right, Combinator::Descendant));
    Ok(Selector {
        compounds: reversed,
        specificity,
        pseudo,
    })
}

fn identifier(text: &str) -> Option<&str> {
    let end = text
        .find(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .unwrap_or(text.len());
    (end > 0).then(|| &text[..end])
}

/// The output is a paged document, so rules for `all` and `print` apply. Conditions on the
/// window size have no meaning there and are not evaluated.
fn applies_to_print(query: &str) -> bool {
    query.split(',').any(|part| {
        let part = part.trim().trim_start_matches("only ").trim();
        matches!(part, "" | "all" | "print")
    })
}

pub(super) fn parse_declarations(text: &str) -> Vec<Declaration> {
    split_top_level(text, b';')
        .filter_map(|item| {
            let (name, value) = item.split_once(':')?;
            let name = name.trim().to_ascii_lowercase();
            let mut value = value.trim();
            let mut important = false;
            if let Some((head, tail)) = value.rsplit_once('!')
                && tail.trim().eq_ignore_ascii_case("important")
            {
                value = head.trim_end();
                important = true;
            }
            if name.is_empty() || value.is_empty() {
                return None;
            }
            Some(Declaration {
                name,
                value: unescape(value),
                important,
            })
        })
        .collect()
}

/// Resolves CSS escapes (`\201C`, `\"`) so that `\75 rl(` is recognised as `url(`.
fn unescape(value: &str) -> String {
    if !value.contains('\\') {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut code = 0u32;
        let mut digits = 0;
        while digits < 6
            && let Some(digit) = chars.peek().and_then(|c| c.to_digit(16))
        {
            code = code * 16 + digit;
            digits += 1;
            chars.next();
        }
        if digits > 0 {
            if chars.peek().is_some_and(char::is_ascii_whitespace) {
                chars.next();
            }
            out.push(
                char::from_u32(code)
                    .filter(|c| *c != '\0')
                    .unwrap_or(char::REPLACEMENT_CHARACTER),
            );
        } else if let Some(escaped) = chars.next() {
            out.push(escaped);
        }
    }
    out
}

pub(super) fn contains_url(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    ["url(", "image(", "image-set(", "src("]
        .iter()
        .any(|f| value.contains(f))
}

fn starts_with(text: &str, prefix: &str) -> bool {
    super::source::strip_prefix_ignore_case(text, prefix).is_some()
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let bytes = css.as_bytes();
    let (mut at, mut copied) = (0, 0);
    while at < bytes.len() {
        match bytes[at] {
            quote @ (b'"' | b'\'') => at = skip_string(bytes, at, quote),
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                out.push_str(&css[copied..at]);
                at = css[at + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| at + 2 + end + 2);
                copied = at;
            }
            _ => at += 1,
        }
    }
    out.push_str(&css[copied..]);
    out
}

/// Position after the string that opens at `at`. A line break ends an unclosed string.
fn skip_string(bytes: &[u8], at: usize, quote: u8) -> usize {
    let mut at = at + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'\n' => return at,
            b if b == quote => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// First byte accepted by `wanted` outside strings and parentheses.
fn find_top_level(text: &str, wanted: impl Fn(u8) -> bool) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut parens = 0usize;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            quote @ (b'"' | b'\'') => {
                at = skip_string(bytes, at, quote);
                continue;
            }
            b'\\' => {
                at += 2;
                continue;
            }
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b if parens == 0 && wanted(b) => return Some(at),
            _ => {}
        }
        at += 1;
    }
    None
}

/// Length of a block body up to its closing brace, or to the end when it is never closed.
fn find_block_end(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            quote @ (b'"' | b'\'') => {
                at = skip_string(bytes, at, quote);
                continue;
            }
            b'\\' => at += 1,
            b'{' => depth += 1,
            b'}' if depth == 0 => return at,
            b'}' => depth -= 1,
            _ => {}
        }
        at += 1;
    }
    text.len()
}

/// Splits at `separator` outside strings and parentheses.
pub(super) fn split_top_level(text: &str, separator: u8) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let current = rest?;
        match find_top_level(current, |b| b == separator) {
            Some(at) => {
                rest = Some(&current[at + 1..]);
                Some(&current[..at])
            }
            None => {
                rest = None;
                Some(current)
            }
        }
    })
}

/// Removes nested `{ ... }` blocks together with their prelude.
fn without_nested_blocks(body: &str) -> (String, bool) {
    if !body.contains('{') {
        return (body.to_string(), false);
    }
    let mut out = String::new();
    let mut rest = body;
    let mut found = false;
    while let Some(at) = find_top_level(rest, |b| b == b';' || b == b'{') {
        if rest.as_bytes()[at] == b';' {
            out.push_str(&rest[..=at]);
            rest = &rest[at + 1..];
        } else {
            found = true;
            let end = at + 1 + find_block_end(&rest[at + 1..]);
            rest = rest.get(end + 1..).unwrap_or_default();
        }
    }
    out.push_str(rest);
    (out, found)
}
