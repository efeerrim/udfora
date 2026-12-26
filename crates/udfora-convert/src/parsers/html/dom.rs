//! Document tree and the HTML tree builder.
//!
//! Implements the parts of the HTML standard's tree construction that decide where text ends up:
//! implied end tags, misnested formatting (adoption agency), table repair with foster parenting,
//! and foreign content. Work, depth and node count are bounded.

use udfora_core::{CoreError, SecurityLimits};

use super::names::{
    CLOSES_PARAGRAPH, FOREIGN_BREAKOUT, FORMATTING, HEADINGS, SCOPE_LIMITS, SPECIAL, TABLE_PARTS,
};
use super::report::{self, Report};
use super::tokenizer::{MAX_ATTRIBUTES, RawKind, StartTag, Token, Tokenizer, is_space};
use crate::error::{ConvertError, Result};

pub(super) type NodeId = u32;

const NONE: NodeId = u32::MAX;
const DOCUMENT: NodeId = 0;
/// Conversion walks the tree recursively, so depth stays bounded even if a caller raises limits.
const MAX_DEPTH: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Namespace {
    Html,
    Svg,
    MathMl,
}

#[derive(Clone)]
pub(super) struct Element {
    pub(super) name: String,
    pub(super) namespace: Namespace,
    attrs: Vec<(String, String)>,
}

impl Element {
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    pub(super) fn has_attr(&self, name: &str) -> bool {
        self.attr(name).is_some()
    }

    pub(super) fn attrs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.attrs.iter().map(|(n, v)| (n.as_str(), v.as_str()))
    }

    pub(super) fn is_html(&self, name: &str) -> bool {
        self.namespace == Namespace::Html && self.name == name
    }
}

pub(super) enum NodeData {
    Document,
    Element(Element),
    Text(String),
}

struct Node {
    parent: NodeId,
    prev: NodeId,
    next: NodeId,
    first: NodeId,
    last: NodeId,
    line: u32,
    data: NodeData,
}

pub(super) struct Dom {
    nodes: Vec<Node>,
    /// The page has no modern doctype, so browsers do not let tables inherit font settings.
    pub(super) quirks: bool,
}

impl Dom {
    pub(super) fn data(&self, id: NodeId) -> &NodeData {
        &self.nodes[id as usize].data
    }

    pub(super) fn element(&self, id: NodeId) -> Option<&Element> {
        match self.data(id) {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    pub(super) fn line(&self, id: NodeId) -> u32 {
        self.nodes[id as usize].line
    }

    pub(super) fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let start = self.nodes[id as usize].first;
        std::iter::successors((start != NONE).then_some(start), |n| {
            let next = self.nodes[*n as usize].next;
            (next != NONE).then_some(next)
        })
    }

    pub(super) fn parent(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.nodes[id as usize].parent;
        (parent != NONE).then_some(parent)
    }

    /// Every node of the document in reading order.
    pub(super) fn all(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.descendants(DOCUMENT)
    }

    /// `root` and everything below it in reading order.
    pub(super) fn descendants(&self, root: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(Some(root), move |n| self.next_in_tree(*n, root))
    }

    fn next_in_tree(&self, id: NodeId, root: NodeId) -> Option<NodeId> {
        let node = &self.nodes[id as usize];
        if node.first != NONE {
            return Some(node.first);
        }
        let mut current = id;
        while current != root {
            let node = &self.nodes[current as usize];
            if node.next != NONE {
                return Some(node.next);
            }
            current = node.parent;
        }
        None
    }

    pub(super) fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        for node in self.descendants(id) {
            if let NodeData::Text(t) = self.data(node) {
                out.push_str(t);
            }
        }
        out
    }

    fn detach(&mut self, id: NodeId) {
        let (parent, prev, next) = {
            let n = &self.nodes[id as usize];
            (n.parent, n.prev, n.next)
        };
        if parent == NONE {
            return;
        }
        if prev == NONE {
            self.nodes[parent as usize].first = next;
        } else {
            self.nodes[prev as usize].next = next;
        }
        if next == NONE {
            self.nodes[parent as usize].last = prev;
        } else {
            self.nodes[next as usize].prev = prev;
        }
        let n = &mut self.nodes[id as usize];
        (n.parent, n.prev, n.next) = (NONE, NONE, NONE);
    }

    fn insert(&mut self, id: NodeId, place: Place) {
        self.detach(id);
        let (parent, prev, next) = match place {
            Place::Append(parent) => (parent, self.nodes[parent as usize].last, NONE),
            Place::Before(sibling) => {
                let s = &self.nodes[sibling as usize];
                (s.parent, s.prev, sibling)
            }
        };
        {
            let n = &mut self.nodes[id as usize];
            (n.parent, n.prev, n.next) = (parent, prev, next);
        }
        if prev == NONE {
            self.nodes[parent as usize].first = id;
        } else {
            self.nodes[prev as usize].next = id;
        }
        if next == NONE {
            self.nodes[parent as usize].last = id;
        } else {
            self.nodes[next as usize].prev = id;
        }
    }

    fn max_depth(&self) -> usize {
        let (mut depth, mut deepest) = (0usize, 0usize);
        let mut current = DOCUMENT;
        loop {
            let node = &self.nodes[current as usize];
            if node.first != NONE {
                current = node.first;
                depth += 1;
                deepest = deepest.max(depth);
                continue;
            }
            loop {
                let node = &self.nodes[current as usize];
                if node.next != NONE {
                    current = node.next;
                    break;
                }
                if node.parent == NONE {
                    return deepest;
                }
                current = node.parent;
                depth -= 1;
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Place {
    Append(NodeId),
    Before(NodeId),
}

/// Entry of the list of active formatting elements.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Formatting {
    Marker,
    Element(NodeId),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Body,
    Table,
    Caption,
    ColumnGroup,
    TableBody,
    Row,
    Cell,
    Select,
}

struct Builder<'a> {
    dom: Dom,
    tokens: Tokenizer<'a>,
    stack: Vec<NodeId>,
    formatting: Vec<Formatting>,
    body: NodeId,
    body_open: bool,
    foster: bool,
    /// The form that has not been closed yet; a second `<form>` inside it is ignored.
    form: Option<NodeId>,
    skip_newline: bool,
    saw_page_start: bool,
    saw_page_end: bool,
    max_nodes: usize,
    max_depth: usize,
    /// Remaining child moves allowed while repairing misnested formatting.
    repair_budget: usize,
}

pub(super) fn parse(source: &str, limits: &SecurityLimits, report: &mut Report) -> Result<Dom> {
    let mut builder = Builder {
        dom: Dom {
            nodes: Vec::new(),
            quirks: true,
        },
        tokens: Tokenizer::new(source),
        stack: Vec::new(),
        formatting: Vec::new(),
        body: NONE,
        body_open: false,
        foster: false,
        form: None,
        skip_newline: false,
        saw_page_start: false,
        saw_page_end: false,
        max_nodes: limits.max_xml_nodes,
        max_depth: limits.max_xml_depth.min(MAX_DEPTH),
        repair_budget: limits.max_xml_nodes.saturating_mul(8),
    };
    builder.start_document()?;
    builder.run()?;
    builder.finish(report)
}

impl Builder<'_> {
    fn start_document(&mut self) -> Result<()> {
        self.new_node(NodeData::Document)?;
        let html = self.new_element("html", Namespace::Html, Vec::new())?;
        self.dom.insert(html, Place::Append(DOCUMENT));
        let head = self.new_element("head", Namespace::Html, Vec::new())?;
        self.dom.insert(head, Place::Append(html));
        self.body = self.new_element("body", Namespace::Html, Vec::new())?;
        self.dom.insert(self.body, Place::Append(html));
        self.stack = vec![html, head];
        Ok(())
    }

    fn run(&mut self) -> Result<()> {
        let empty_document = self.dom.nodes.len();
        loop {
            self.tokens.allow_cdata = self.in_foreign_content();
            match self.tokens.next_token()? {
                Token::Eof => return Ok(()),
                Token::Doctype(text) => {
                    if self.dom.nodes.len() == empty_document && !self.saw_page_start {
                        self.dom.quirks = is_quirks_doctype(&text);
                    }
                }
                Token::Text(text) => {
                    let text = match text.strip_prefix('\n') {
                        Some(rest) if self.skip_newline => rest,
                        _ => &text,
                    };
                    self.skip_newline = false;
                    if !text.is_empty() {
                        self.handle_text(text)?;
                    }
                }
                Token::Start(tag) => {
                    self.skip_newline = false;
                    self.handle_start(tag)?;
                }
                Token::End(name) => {
                    self.skip_newline = false;
                    self.handle_end(&name)?;
                }
            }
        }
    }

    fn finish(self, report: &mut Report) -> Result<Dom> {
        if let Some(line) = self.tokens.truncated_at {
            report.add(report::INPUT_TRUNCATED, line);
        } else if !self.saw_page_end {
            let open_table = self.stack.iter().rev().find(|id| self.is(**id, "table"));
            if let Some(table) = open_table {
                report.add(report::MISSING_END_TAG, self.dom.line(*table));
            } else if self.saw_page_start {
                report.add(report::MISSING_END_TAG, self.tokens.line());
            }
        }
        // Repairing misnested tags can nest the tree deeper than the stack of open elements.
        if self.dom.max_depth() > self.max_depth + 2 {
            return Err(depth_error(self.max_depth));
        }
        Ok(self.dom)
    }

    // ---- node creation ----------------------------------------------------------------------

    fn new_node(&mut self, data: NodeData) -> Result<NodeId> {
        let id = self.dom.nodes.len();
        if id >= self.max_nodes || id >= NONE as usize {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "HTML document has more than {} nodes",
                self.max_nodes
            ))
            .into());
        }
        self.dom.nodes.push(Node {
            parent: NONE,
            prev: NONE,
            next: NONE,
            first: NONE,
            last: NONE,
            line: self.tokens.line(),
            data,
        });
        Ok(id as NodeId)
    }

    fn new_element(
        &mut self,
        name: &str,
        namespace: Namespace,
        attrs: Vec<(String, String)>,
    ) -> Result<NodeId> {
        self.new_node(NodeData::Element(Element {
            name: name.to_string(),
            namespace,
            attrs,
        }))
    }

    fn push(&mut self, id: NodeId) -> Result<()> {
        if self.stack.len() >= self.max_depth {
            return Err(depth_error(self.max_depth));
        }
        self.stack.push(id);
        Ok(())
    }

    /// The standard's "appropriate place for inserting a node".
    fn place_for(&self, target: NodeId) -> Place {
        if self.foster
            && self.is_any(target, &["table", "tbody", "tfoot", "thead", "tr"])
            && let Some(index) = self.stack.iter().rposition(|id| self.is(*id, "table"))
        {
            let table = self.stack[index];
            return if self.dom.parent(table).is_some() {
                Place::Before(table)
            } else {
                Place::Append(self.stack[index.saturating_sub(1)])
            };
        }
        Place::Append(target)
    }

    fn insert_element(&mut self, tag: StartTag, namespace: Namespace) -> Result<NodeId> {
        let id = self.new_element(&tag.name, namespace, tag.attrs)?;
        let place = self.place_for(self.current());
        self.dom.insert(id, place);
        Ok(id)
    }

    fn open(&mut self, tag: StartTag) -> Result<NodeId> {
        let closes_itself = self.tokens.xml && tag.self_closing;
        let id = self.insert_element(tag, Namespace::Html)?;
        if !closes_itself {
            self.push(id)?;
        }
        Ok(id)
    }

    /// Opens an element whose content must not leak formatting to the outside.
    fn open_scoped(&mut self, tag: StartTag) -> Result<()> {
        let id = self.open(tag)?;
        if self.current() == id {
            self.formatting.push(Formatting::Marker);
        }
        Ok(())
    }

    fn open_implied(&mut self, name: &str) -> Result<()> {
        self.open(StartTag {
            name: name.to_string(),
            attrs: Vec::new(),
            self_closing: false,
        })?;
        Ok(())
    }

    fn open_raw(&mut self, tag: StartTag, kind: RawKind) -> Result<()> {
        let name = tag.name.clone();
        let id = self.open(tag)?;
        if self.current() == id {
            self.tokens.enter_raw(&name, kind);
        }
        Ok(())
    }

    fn insert_text(&mut self, text: &str) -> Result<()> {
        let place = self.place_for(self.current());
        let neighbour = match place {
            Place::Append(parent) => self.dom.nodes[parent as usize].last,
            Place::Before(sibling) => self.dom.nodes[sibling as usize].prev,
        };
        if neighbour != NONE
            && let NodeData::Text(existing) = &mut self.dom.nodes[neighbour as usize].data
        {
            existing.push_str(text);
            return Ok(());
        }
        let id = self.new_node(NodeData::Text(text.to_string()))?;
        self.dom.insert(id, place);
        Ok(())
    }

    // ---- stack queries ----------------------------------------------------------------------

    fn current(&self) -> NodeId {
        self.stack.last().copied().unwrap_or(self.body)
    }

    fn is(&self, id: NodeId, name: &str) -> bool {
        self.dom.element(id).is_some_and(|e| e.is_html(name))
    }

    fn is_any(&self, id: NodeId, names: &[&str]) -> bool {
        self.dom
            .element(id)
            .is_some_and(|e| e.namespace == Namespace::Html && names.contains(&e.name.as_str()))
    }

    fn is_open(&self, name: &str) -> bool {
        self.stack.iter().any(|id| self.is(*id, name))
    }

    fn in_scope(&self, names: &[&str], extra_limits: &[&str]) -> bool {
        for id in self.stack.iter().rev() {
            if self.is_any(*id, names) {
                return true;
            }
            if self.is_any(*id, SCOPE_LIMITS)
                || self.is_any(*id, extra_limits)
                || self.is_integration_point(*id)
            {
                return false;
            }
        }
        false
    }

    fn in_table_scope(&self, names: &[&str]) -> bool {
        for id in self.stack.iter().rev() {
            if self.is_any(*id, names) {
                return true;
            }
            if self.is_any(*id, &["html", "table", "template"]) {
                return false;
            }
        }
        false
    }

    fn mode(&self) -> Mode {
        for id in self.stack.iter().rev() {
            let Some(e) = self.dom.element(*id) else {
                continue;
            };
            if e.namespace != Namespace::Html {
                continue;
            }
            match e.name.as_str() {
                "select" => return Mode::Select,
                "td" | "th" => return Mode::Cell,
                "tr" => return Mode::Row,
                "tbody" | "thead" | "tfoot" => return Mode::TableBody,
                "caption" => return Mode::Caption,
                "colgroup" => return Mode::ColumnGroup,
                "table" => return Mode::Table,
                "template" | "body" => return Mode::Body,
                _ => {}
            }
        }
        Mode::Body
    }

    fn is_integration_point(&self, id: NodeId) -> bool {
        self.dom.element(id).is_some_and(|e| match e.namespace {
            Namespace::Html => false,
            Namespace::Svg => matches!(e.name.as_str(), "foreignobject" | "desc" | "title"),
            Namespace::MathMl => matches!(
                e.name.as_str(),
                "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml"
            ),
        })
    }

    fn in_foreign_content(&self) -> bool {
        let current = self.current();
        self.dom
            .element(current)
            .is_some_and(|e| e.namespace != Namespace::Html)
            && !self.is_integration_point(current)
    }

    fn pop_until(&mut self, names: &[&str]) {
        while let Some(id) = self.stack.pop() {
            if self.is_any(id, names) {
                return;
            }
        }
    }

    /// Closes elements down to the nearest one in `names`, which stays open.
    fn clear_to(&mut self, names: &[&str]) {
        while self.stack.len() > 2 && !self.is_any(self.current(), names) {
            self.stack.pop();
        }
    }

    fn close_implied(&mut self, except: &str) {
        const IMPLIED: &[&str] = &[
            "dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc",
        ];
        while self.is_any(self.current(), IMPLIED) && !self.is(self.current(), except) {
            self.stack.pop();
        }
    }

    fn close_p(&mut self) {
        if self.in_scope(&["p"], &["button"]) {
            self.pop_until(&["p"]);
        }
    }

    // ---- active formatting elements -----------------------------------------------------------

    fn push_formatting(&mut self, id: NodeId) {
        let mut same = 0;
        let mut earliest = None;
        for (index, entry) in self.formatting.iter().enumerate().rev() {
            let Formatting::Element(other) = entry else {
                break;
            };
            if let (Some(a), Some(b)) = (self.dom.element(*other), self.dom.element(id))
                && a.name == b.name
                && a.attrs == b.attrs
            {
                same += 1;
                earliest = Some(index);
            }
        }
        if same >= 3
            && let Some(index) = earliest
        {
            self.formatting.remove(index);
        }
        self.formatting.push(Formatting::Element(id));
    }

    fn clear_formatting_to_marker(&mut self) {
        while let Some(entry) = self.formatting.pop() {
            if entry == Formatting::Marker {
                return;
            }
        }
    }

    fn reconstruct_formatting(&mut self) -> Result<()> {
        let last_open = self.formatting.iter().rposition(|entry| match entry {
            Formatting::Marker => true,
            Formatting::Element(id) => self.stack.contains(id),
        });
        for index in last_open.map_or(0, |i| i + 1)..self.formatting.len() {
            let Formatting::Element(old) = self.formatting[index] else {
                continue;
            };
            let id = self.clone_element(old)?;
            let place = self.place_for(self.current());
            self.dom.insert(id, place);
            self.push(id)?;
            self.formatting[index] = Formatting::Element(id);
        }
        Ok(())
    }

    fn clone_element(&mut self, id: NodeId) -> Result<NodeId> {
        match self.dom.element(id).cloned() {
            Some(element) => self.new_node(NodeData::Element(element)),
            None => Ok(id),
        }
    }

    /// The standard's "adoption agency algorithm" for end tags of misnested formatting.
    fn adopt(&mut self, subject: &str) -> Result<()> {
        let current = self.current();
        if self.is(current, subject) && !self.formatting.contains(&Formatting::Element(current)) {
            self.stack.pop();
            return Ok(());
        }
        for _ in 0..8 {
            let Some((list_index, formatting)) = self.active_formatting(subject) else {
                self.close_any_other(subject);
                return Ok(());
            };
            let Some(stack_index) = self.stack.iter().rposition(|id| *id == formatting) else {
                self.formatting.remove(list_index);
                return Ok(());
            };
            if !self.in_scope(&[subject], &[]) {
                return Ok(());
            }
            let furthest_index =
                (stack_index + 1..self.stack.len()).find(|i| self.is_special(self.stack[*i]));
            let Some(furthest_index) = furthest_index else {
                self.close_from(stack_index);
                self.formatting.remove(list_index);
                return Ok(());
            };
            self.adopt_once(list_index, stack_index, furthest_index)?;
        }
        Ok(())
    }

    /// One round of the adoption agency: closes the formatting element around the block at
    /// `furthest_index` and reopens it inside that block.
    fn adopt_once(
        &mut self,
        list_index: usize,
        stack_index: usize,
        furthest_index: usize,
    ) -> Result<()> {
        let formatting = self.stack[stack_index];
        let furthest = self.stack[furthest_index];
        let ancestor = self.stack[stack_index - 1];
        let mut bookmark = list_index;
        let mut last = furthest;
        let mut index = furthest_index;
        for inner in 1.. {
            index -= 1;
            let node = self.stack[index];
            if node == formatting {
                break;
            }
            let entry = Formatting::Element(node);
            let mut position = self.formatting.iter().position(|e| *e == entry);
            if inner > 3
                && let Some(i) = position.take()
            {
                self.formatting.remove(i);
                bookmark -= usize::from(i < bookmark);
            }
            let Some(position) = position else {
                self.stack.remove(index);
                continue;
            };
            let clone = self.clone_element(node)?;
            self.formatting[position] = Formatting::Element(clone);
            self.stack[index] = clone;
            if last == furthest {
                bookmark = position + 1;
            }
            self.dom.insert(last, Place::Append(clone));
            last = clone;
        }
        let place = self.place_for(ancestor);
        self.dom.insert(last, place);

        let clone = self.clone_element(formatting)?;
        while let Some(child) = self.first_child(furthest) {
            self.repair_budget = self.repair_budget.checked_sub(1).ok_or_else(|| {
                CoreError::SecurityLimitExceeded("HTML formatting tags are too misnested".into())
            })?;
            self.dom.insert(child, Place::Append(clone));
        }
        self.dom.insert(clone, Place::Append(furthest));

        let entry = Formatting::Element(formatting);
        if let Some(i) = self.formatting.iter().position(|e| *e == entry) {
            self.formatting.remove(i);
            bookmark -= usize::from(i < bookmark);
        }
        let bookmark = bookmark.min(self.formatting.len());
        self.formatting.insert(bookmark, Formatting::Element(clone));
        self.stack.retain(|id| *id != formatting);
        let below = self
            .stack
            .iter()
            .position(|id| *id == furthest)
            .map_or(self.stack.len(), |i| i + 1);
        self.stack.insert(below, clone);
        Ok(())
    }

    fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.dom.children(id).next()
    }

    /// Latest active formatting element with this name after the last marker.
    fn active_formatting(&self, name: &str) -> Option<(usize, NodeId)> {
        self.formatting
            .iter()
            .enumerate()
            .rev()
            .take_while(|(_, e)| **e != Formatting::Marker)
            .find_map(|(i, e)| match e {
                Formatting::Element(id) if self.is(*id, name) => Some((i, *id)),
                _ => None,
            })
    }

    fn close_from(&mut self, index: usize) {
        self.stack.drain(index..);
    }

    fn close_any_other(&mut self, name: &str) {
        for index in (0..self.stack.len()).rev() {
            let id = self.stack[index];
            if self.is(id, name) {
                self.close_from(index);
                return;
            }
            if self.is_special(id) {
                return;
            }
        }
    }

    fn is_special(&self, id: NodeId) -> bool {
        self.is_any(id, SPECIAL) || self.is_integration_point(id)
    }

    // ---- tokens -------------------------------------------------------------------------------

    fn handle_text(&mut self, text: &str) -> Result<()> {
        let blank = text.bytes().all(is_space);
        if !self.body_open {
            if !self.is_any(self.current(), &["html", "head"]) {
                return self.insert_text(text);
            }
            if blank {
                return Ok(());
            }
            self.open_body();
        }
        if self.in_foreign_content() {
            return self.insert_text(text);
        }
        let current = self.current();
        if self.is_any(current, &["table", "tbody", "thead", "tfoot", "tr"]) && !blank {
            return self.with_foster(|b| {
                b.reconstruct_formatting()?;
                b.insert_text(text)
            });
        }
        if self.is(current, "colgroup") {
            if blank {
                return Ok(());
            }
            self.stack.pop();
            return self.handle_text(text);
        }
        let keeps_formatting_closed = [
            "script", "style", "title", "textarea", "table", "tbody", "thead", "tfoot", "tr",
        ];
        if !self.is_any(current, &keeps_formatting_closed) {
            self.reconstruct_formatting()?;
        }
        self.insert_text(text)
    }

    fn with_foster(&mut self, action: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        self.foster = true;
        let result = action(self);
        self.foster = false;
        result
    }

    fn open_body(&mut self) {
        self.body_open = true;
        self.close_from(1);
        self.stack.push(self.body);
    }

    fn merge_attrs(&mut self, id: NodeId, attrs: Vec<(String, String)>) {
        if let NodeData::Element(e) = &mut self.dom.nodes[id as usize].data {
            for (name, value) in attrs {
                if e.attrs.len() < MAX_ATTRIBUTES && !e.has_attr(&name) {
                    e.attrs.push((name, value));
                }
            }
        }
    }

    fn handle_start(&mut self, tag: StartTag) -> Result<()> {
        if self.in_foreign_content() {
            return self.start_in_foreign(tag);
        }
        if matches!(tag.name.as_str(), "html" | "head" | "body") && self.is_open("template") {
            return Ok(());
        }
        match tag.name.as_str() {
            "html" => {
                self.saw_page_start = true;
                let html = self.stack[0];
                self.merge_attrs(html, tag.attrs);
                return Ok(());
            }
            "head" => return Ok(()),
            "body" => {
                self.saw_page_start = true;
                if !self.body_open {
                    self.open_body();
                }
                self.merge_attrs(self.body, tag.attrs);
                return Ok(());
            }
            _ => {}
        }
        if !self.body_open {
            let head_tag = matches!(
                tag.name.as_str(),
                "base" | "basefont" | "link" | "meta" | "title" | "style" | "script" | "template"
            );
            if head_tag || self.is_open("template") {
                return self.start_in_body(tag);
            }
            self.open_body();
        }
        let name = tag.name.as_str();
        match self.mode() {
            Mode::Body => self.start_in_body(tag),
            Mode::Table => self.start_in_table(tag),
            Mode::Caption => {
                if TABLE_PARTS.contains(&name) {
                    self.close_scoped(&["caption"]);
                    return self.handle_start(tag);
                }
                self.start_in_body(tag)
            }
            Mode::ColumnGroup => {
                if name == "col" {
                    self.insert_element(tag, Namespace::Html)?;
                    return Ok(());
                }
                self.pop_until(&["colgroup"]);
                self.handle_start(tag)
            }
            Mode::TableBody => match name {
                "tr" => {
                    self.clear_to(&["tbody", "thead", "tfoot"]);
                    self.open(tag)?;
                    Ok(())
                }
                "td" | "th" => {
                    self.clear_to(&["tbody", "thead", "tfoot"]);
                    self.open_implied("tr")?;
                    self.handle_start(tag)
                }
                "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" => {
                    self.pop_until(&["tbody", "thead", "tfoot"]);
                    self.handle_start(tag)
                }
                _ => self.start_in_table(tag),
            },
            Mode::Row => match name {
                "td" | "th" => {
                    self.clear_to(&["tr"]);
                    self.open_scoped(tag)
                }
                "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr" => {
                    self.pop_until(&["tr"]);
                    self.handle_start(tag)
                }
                _ => self.start_in_table(tag),
            },
            Mode::Cell => {
                if TABLE_PARTS.contains(&name) {
                    self.close_scoped(&["td", "th"]);
                    return self.handle_start(tag);
                }
                self.start_in_body(tag)
            }
            Mode::Select => self.start_in_select(tag),
        }
    }

    fn start_in_select(&mut self, tag: StartTag) -> Result<()> {
        match tag.name.as_str() {
            "option" => {
                if self.is(self.current(), "option") {
                    self.stack.pop();
                }
                self.open(tag)?;
            }
            "optgroup" => {
                while self.is_any(self.current(), &["option", "optgroup"]) {
                    self.stack.pop();
                }
                self.open(tag)?;
            }
            "select" => self.pop_until(&["select"]),
            "input" | "textarea" => {
                self.pop_until(&["select"]);
                return self.handle_start(tag);
            }
            "script" | "template" => return self.start_in_body(tag),
            name if (TABLE_PARTS.contains(&name) || name == "table") && self.is_open("table") => {
                self.pop_until(&["select"]);
                return self.handle_start(tag);
            }
            _ => {}
        }
        Ok(())
    }

    fn start_in_table(&mut self, tag: StartTag) -> Result<()> {
        match tag.name.as_str() {
            "caption" => {
                self.clear_to(&["table"]);
                self.open_scoped(tag)?;
            }
            "colgroup" | "tbody" | "tfoot" | "thead" => {
                self.clear_to(&["table"]);
                self.open(tag)?;
            }
            "col" => {
                self.clear_to(&["table"]);
                self.open_implied("colgroup")?;
                return self.handle_start(tag);
            }
            "td" | "th" | "tr" => {
                self.clear_to(&["table"]);
                self.open_implied("tbody")?;
                return self.handle_start(tag);
            }
            "table" => {
                self.pop_until(&["table"]);
                return self.handle_start(tag);
            }
            "style" | "script" | "template" => return self.start_in_body(tag),
            // The form box itself has no visual effect and must not pull rows out of the table.
            "form" => self.form = self.form.or(Some(DOCUMENT)),
            _ => return self.with_foster(|b| b.start_in_body(tag)),
        }
        Ok(())
    }

    fn start_in_foreign(&mut self, tag: StartTag) -> Result<()> {
        let visual_font = tag.name == "font"
            && tag
                .attrs
                .iter()
                .any(|(n, _)| matches!(n.as_str(), "color" | "face" | "size"));
        if visual_font || FOREIGN_BREAKOUT.contains(&tag.name.as_str()) {
            while self.in_foreign_content() {
                self.stack.pop();
            }
            return self.handle_start(tag);
        }
        let namespace = self
            .dom
            .element(self.current())
            .map_or(Namespace::Html, |e| e.namespace);
        self.open_foreign(tag, namespace)
    }

    fn open_foreign(&mut self, tag: StartTag, namespace: Namespace) -> Result<()> {
        let self_closing = tag.self_closing;
        let id = self.insert_element(tag, namespace)?;
        if !self_closing {
            self.push(id)?;
        }
        Ok(())
    }

    fn start_in_body(&mut self, tag: StartTag) -> Result<()> {
        match tag.name.as_str() {
            "base" | "basefont" | "bgsound" | "link" | "meta" | "param" | "source" | "track"
            | "frame" => {
                self.insert_element(tag, Namespace::Html)?;
            }
            "title" => self.open_raw(tag, RawKind::Escapable)?,
            "style" | "noframes" | "noembed" | "iframe" => self.open_raw(tag, RawKind::Raw)?,
            "script" => self.open_raw(tag, RawKind::Script)?,
            "template" => self.open_scoped(tag)?,
            "caption" | "col" | "colgroup" | "frameset" | "tbody" | "td" | "tfoot" | "th"
            | "thead" | "tr" => {}
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_p();
                if self.is_any(self.current(), HEADINGS) {
                    self.stack.pop();
                }
                self.open(tag)?;
            }
            "pre" | "listing" => {
                self.close_p();
                self.open(tag)?;
                self.skip_newline = true;
            }
            "li" => self.open_item(tag, &["li"])?,
            "dd" | "dt" => self.open_item(tag, &["dd", "dt"])?,
            "plaintext" => {
                self.close_p();
                self.open_raw(tag, RawKind::Plain)?;
            }
            "form" => {
                if self.form.is_none() {
                    self.close_p();
                    self.form = Some(self.open(tag)?);
                }
            }
            "button" => {
                if self.in_scope(&["button"], &[]) {
                    self.pop_until(&["button"]);
                }
                self.reconstruct_formatting()?;
                self.open(tag)?;
            }
            "a" => {
                if let Some((_, id)) = self.active_formatting("a") {
                    self.adopt("a")?;
                    self.formatting.retain(|e| *e != Formatting::Element(id));
                    self.stack.retain(|e| *e != id);
                }
                self.open_formatting(tag)?;
            }
            "nobr" => {
                self.reconstruct_formatting()?;
                if self.in_scope(&["nobr"], &[]) {
                    self.adopt("nobr")?;
                }
                self.open_formatting(tag)?;
            }
            name if FORMATTING.contains(&name) => self.open_formatting(tag)?,
            "applet" | "marquee" | "object" => {
                self.reconstruct_formatting()?;
                self.open_scoped(tag)?;
            }
            "table" => {
                if !self.dom.quirks {
                    self.close_p();
                }
                self.open(tag)?;
            }
            "area" | "br" | "embed" | "img" | "keygen" | "wbr" | "input" => {
                self.reconstruct_formatting()?;
                self.insert_element(tag, Namespace::Html)?;
            }
            "image" => {
                let name = "img".to_string();
                return self.start_in_body(StartTag { name, ..tag });
            }
            "hr" => {
                self.close_p();
                self.insert_element(tag, Namespace::Html)?;
            }
            "textarea" => {
                self.reconstruct_formatting()?;
                self.open_raw(tag, RawKind::Escapable)?;
                self.skip_newline = true;
            }
            "xmp" => {
                self.close_p();
                self.reconstruct_formatting()?;
                self.open_raw(tag, RawKind::Raw)?;
            }
            "optgroup" | "option" => {
                if self.is(self.current(), "option") {
                    self.stack.pop();
                }
                self.reconstruct_formatting()?;
                self.open(tag)?;
            }
            "rb" | "rp" | "rt" | "rtc" => {
                if self.in_scope(&["ruby"], &[]) {
                    self.close_implied("rtc");
                }
                self.open(tag)?;
            }
            "svg" => {
                self.reconstruct_formatting()?;
                self.open_foreign(tag, Namespace::Svg)?;
            }
            "math" => {
                self.reconstruct_formatting()?;
                self.open_foreign(tag, Namespace::MathMl)?;
            }
            name if CLOSES_PARAGRAPH.contains(&name) => {
                self.close_p();
                self.open(tag)?;
            }
            _ => {
                self.reconstruct_formatting()?;
                self.open(tag)?;
            }
        }
        Ok(())
    }

    fn open_formatting(&mut self, tag: StartTag) -> Result<()> {
        self.reconstruct_formatting()?;
        let id = self.open(tag)?;
        if self.current() == id {
            self.push_formatting(id);
        }
        Ok(())
    }

    /// Opens a list item, closing the previous item of the same list first.
    fn open_item(&mut self, tag: StartTag, names: &[&str]) -> Result<()> {
        for index in (0..self.stack.len()).rev() {
            let id = self.stack[index];
            if self.is_any(id, names) {
                self.close_from(index);
                break;
            }
            if self.is_special(id) && !self.is_any(id, &["address", "div", "p"]) {
                break;
            }
        }
        self.close_p();
        self.open(tag)?;
        Ok(())
    }

    fn close_scoped(&mut self, names: &[&str]) {
        self.pop_until(names);
        self.clear_formatting_to_marker();
    }

    fn handle_end(&mut self, name: &str) -> Result<()> {
        if name == "body" || name == "html" {
            self.saw_page_end = true;
            return Ok(());
        }
        if !self.body_open {
            if name != "br" && name != "p" {
                if name == "template" {
                    return self.end_in_body(name);
                }
                self.close_any_other(name);
                return Ok(());
            }
            self.open_body();
        }
        // Unlike start tags, an end tag is a foreign one even directly inside `<svg><title>`.
        let is_foreign = self
            .dom
            .element(self.current())
            .is_some_and(|e| e.namespace != Namespace::Html);
        if is_foreign && self.end_in_foreign(name) {
            return Ok(());
        }
        const GROUPS: &[&str] = &["tbody", "thead", "tfoot"];
        match self.mode() {
            Mode::Select if name != "select" => match name {
                "option" | "optgroup" => {
                    if name == "optgroup" && self.is(self.current(), "option") {
                        self.stack.pop();
                    }
                    if self.is(self.current(), name) {
                        self.stack.pop();
                    }
                }
                "script" | "template" => return self.end_in_body(name),
                _ if (TABLE_PARTS.contains(&name) || name == "table")
                    && self.in_table_scope(&[name]) =>
                {
                    self.pop_until(&["select"]);
                    return self.handle_end(name);
                }
                _ => {}
            },
            Mode::Caption if name == "caption" => self.close_scoped(&["caption"]),
            Mode::Caption if name == "table" => {
                self.close_scoped(&["caption"]);
                return self.handle_end(name);
            }
            Mode::Cell if name == "td" || name == "th" => {
                if self.in_table_scope(&[name]) {
                    self.close_scoped(&[name]);
                }
            }
            Mode::Cell if name == "table" || name == "tr" || GROUPS.contains(&name) => {
                if self.in_table_scope(&[name]) {
                    self.close_scoped(&["td", "th"]);
                    return self.handle_end(name);
                }
            }
            Mode::Caption | Mode::Cell if TABLE_PARTS.contains(&name) => {}
            Mode::Row if name == "tr" => self.pop_until(&["tr"]),
            Mode::Row if name == "table" || GROUPS.contains(&name) => {
                if self.in_table_scope(&[name]) {
                    self.pop_until(&["tr"]);
                    return self.handle_end(name);
                }
            }
            Mode::TableBody if GROUPS.contains(&name) => {
                if self.in_table_scope(&[name]) {
                    self.pop_until(&[name]);
                }
            }
            Mode::ColumnGroup => {
                self.pop_until(&["colgroup"]);
                if name != "colgroup" {
                    return self.handle_end(name);
                }
            }
            Mode::Row | Mode::TableBody | Mode::Table => {
                if name == "table" {
                    self.pop_until(&["table"]);
                } else if !TABLE_PARTS.contains(&name) && name != "form" {
                    return self.with_foster(|b| b.end_in_body(name));
                }
            }
            _ => return self.end_in_body(name),
        }
        Ok(())
    }

    /// Returns `true` when the end tag was fully handled inside `<svg>` or `<math>`.
    fn end_in_foreign(&mut self, name: &str) -> bool {
        if name == "br" || name == "p" {
            while self.in_foreign_content() {
                self.stack.pop();
            }
            return false;
        }
        for index in (1..self.stack.len()).rev() {
            let Some(e) = self.dom.element(self.stack[index]) else {
                break;
            };
            if e.namespace == Namespace::Html {
                break;
            }
            if e.name == name {
                self.close_from(index);
                return true;
            }
        }
        !self.is_open(name)
    }

    fn end_in_body(&mut self, name: &str) -> Result<()> {
        match name {
            "p" => {
                if !self.in_scope(&["p"], &["button"]) {
                    self.open_implied("p")?;
                }
                self.close_p();
            }
            "br" => {
                self.reconstruct_formatting()?;
                self.open_implied("br")?;
                self.stack.pop();
            }
            "li" => {
                if self.in_scope(&["li"], &["ol", "ul"]) {
                    self.pop_until(&["li"]);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if self.in_scope(HEADINGS, &[]) {
                    self.pop_until(HEADINGS);
                }
            }
            "a" | "nobr" => self.adopt(name)?,
            _ if FORMATTING.contains(&name) => self.adopt(name)?,
            "applet" | "marquee" | "object" => {
                if self.in_scope(&[name], &[]) {
                    self.close_scoped(&[name]);
                }
            }
            "template" => {
                if self.is_open("template") {
                    self.close_scoped(&["template"]);
                }
            }
            "select" => {
                if self.in_table_scope(&["select"]) {
                    self.pop_until(&["select"]);
                }
            }
            "form" => {
                if let Some(form) = self.form.take()
                    && self.in_scope(&["form"], &[])
                {
                    while self.is_any(
                        self.current(),
                        &["dd", "dt", "li", "optgroup", "option", "p", "rp", "rt"],
                    ) {
                        self.stack.pop();
                    }
                    self.stack.retain(|id| *id != form);
                }
            }
            _ if CLOSES_PARAGRAPH.contains(&name)
                || matches!(name, "dd" | "dt" | "button" | "pre" | "listing") =>
            {
                if self.in_scope(&[name], &[]) {
                    self.pop_until(&[name]);
                }
            }
            _ => self.close_any_other(name),
        }
        Ok(())
    }
}

fn depth_error(max: usize) -> ConvertError {
    CoreError::SecurityLimitExceeded(format!("HTML elements are nested deeper than {max} levels"))
        .into()
}

fn is_quirks_doctype(text: &str) -> bool {
    let Some(rest) = text.trim().strip_prefix("html") else {
        return true;
    };
    if !rest.contains("public") {
        return false;
    }
    let loose_401 = (rest.contains("html 4.01 transitional")
        || rest.contains("html 4.01 frameset"))
        && !rest.contains("http");
    loose_401
        || rest.contains("html 4.0 transitional")
        || rest.contains("html 4.0 frameset")
        || rest.contains("html 3")
        || rest.contains("html 2")
        || rest.contains("//ietf//")
}
