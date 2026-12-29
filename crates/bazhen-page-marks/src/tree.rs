//! The document a page makes, as far as the order of its marks needs it: its elements and where each
//! stands, no text.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::StrTendril;
use html5ever::{Attribute, ExpandedName, LocalName, Namespace, QualName};

use crate::{DEEPEST, LONGEST, MOST_ELEMENTS, Marked, Marks, Most, Time, Unread};

/// What the parser holds of a node: its place in the tree, and its name.
#[derive(Debug, Clone)]
pub(crate) struct Handle {
    at: usize,
    of: Rc<Named>,
}

#[derive(Debug)]
struct Named {
    name: QualName,
    /// Whether it is a place in `MathML` where HTML goes on.
    holds_html: bool,
}

/// Where the document stands in the tree.
const DOCUMENT: usize = 0;
/// Where a comment stands, which isn't kept: nowhere.
const NOWHERE: usize = usize::MAX;

#[derive(Debug, Default)]
struct Node {
    parent: Option<usize>,
    before: Option<usize>,
    after: Option<usize>,
    first: Option<usize>,
    last: Option<usize>,
    depth: usize,
    /// Where a template keeps what is in it, which is no part of the document.
    kept: Option<usize>,
    decision: Option<StrTendril>,
    option: Option<StrTendril>,
}

#[derive(Debug)]
struct Nodes {
    all: Vec<Node>,
    unread: Option<Unread>,
}

impl Nodes {
    fn get(&self, at: usize) -> Option<&Node> {
        self.all.get(at)
    }

    fn change(&mut self, at: Option<usize>, change: impl FnOnce(&mut Node)) {
        if let Some(node) = at.and_then(|at| self.all.get_mut(at)) {
            change(node);
        }
    }

    fn add(&mut self, node: Node) -> usize {
        if self.all.len() > MOST_ELEMENTS {
            self.unread.get_or_insert(Unread::TooMany);
        }
        self.all.push(node);
        self.all.len() - 1
    }

    /// The value of `attrs`' own `name`: the first, as the parser drops any after it. The page is given
    /// up at one that is too long, as the elements a browser repeats have theirs each.
    fn mark(&mut self, attrs: &[Attribute], name: &str) -> Option<StrTendril> {
        let named = |attr: &&Attribute| &*attr.name.local == name;
        let value = attrs.iter().find(named).map(|attr| attr.value.clone())?;
        if value.len() > LONGEST {
            self.unread.get_or_insert(Unread::TooLong);
            return None;
        }
        Some(value)
    }

    fn take_out(&mut self, at: usize) {
        let Some(&Node {
            parent,
            before,
            after,
            ..
        }) = self.get(at)
        else {
            return;
        };
        self.change(before, |node| node.after = after);
        self.change(after, |node| node.before = before);
        self.change(parent, |node| {
            if node.first == Some(at) {
                node.first = after;
            }
            if node.last == Some(at) {
                node.last = before;
            }
        });
        self.change(Some(at), |node| {
            (node.parent, node.before, node.after) = (None, None, None);
        });
    }

    /// Puts `at` into `parent`, before `after`, or last where that is nothing.
    fn put(&mut self, at: usize, parent: usize, after: Option<usize>) {
        if self.get(at).is_none() {
            return;
        }
        self.take_out(at);
        let Some(holder) = self.get(parent) else {
            return;
        };
        let depth = holder.depth + 1;
        let before = match after {
            Some(after) => self.get(after).and_then(|node| node.before),
            None => holder.last,
        };
        if depth > DEEPEST {
            self.unread.get_or_insert(Unread::TooDeep);
        }
        self.change(before, |node| node.after = Some(at));
        self.change(after, |node| node.before = Some(at));
        self.change(Some(parent), |node| {
            if before.is_none() {
                node.first = Some(at);
            }
            if after.is_none() {
                node.last = Some(at);
            }
        });
        self.change(Some(at), |node| {
            (node.parent, node.before, node.after) = (Some(parent), before, after);
            node.depth = depth;
        });
    }

    /// The node after `at` in the document's order.
    fn next(&self, at: usize) -> Option<usize> {
        let mut node = self.get(at)?;
        if node.first.is_some() {
            return node.first;
        }
        while node.after.is_none() {
            node = self.get(node.parent?)?;
        }
        node.after
    }
}

/// The tree as the parser builds it.
#[derive(Debug)]
pub(crate) struct Tree {
    nodes: RefCell<Nodes>,
    document: Handle,
    most: Most,
    time: Time,
}

impl Tree {
    pub(crate) fn new(most: Most, time: Time) -> Self {
        let name = QualName::new(None, Namespace::from(""), LocalName::from(""));
        let of = Rc::new(Named {
            name,
            holds_html: false,
        });
        Self {
            nodes: RefCell::new(Nodes {
                all: vec![Node::default()],
                unread: None,
            }),
            document: Handle { at: DOCUMENT, of },
            most,
            time,
        }
    }

    /// Why the page is to be read no further, once it is so.
    pub(crate) fn unread(&self) -> Option<Unread> {
        self.nodes.borrow().unread
    }

    fn nothing(&self) -> Handle {
        let of = Rc::clone(&self.document.of);
        Handle { at: NOWHERE, of }
    }
}

/// How many elements are walked between two looks at the time.
const STRIDE: usize = 1024;

impl TreeSink for Tree {
    type Handle = Handle;
    type Output = Result<Marks, Unread>;
    type ElemName<'a> = ExpandedName<'a>;

    /// The words of a mark are copied only where they are given out, and those given out are few.
    fn finish(self) -> Self::Output {
        let Self {
            nodes, most, time, ..
        } = self;
        let nodes = nodes.into_inner();
        if let Some(unread) = nodes.unread {
            return Err(unread);
        }
        let mut marks = Marks::default();
        let mut next = nodes.next(DOCUMENT);
        for walked in 0_usize.. {
            if walked % STRIDE == 0 && time.is_up() {
                return Err(Unread::TooSlow);
            }
            let Some((at, node)) = next.and_then(|at| Some((at, nodes.get(at)?))) else {
                break;
            };
            next = nodes.next(at);
            if let Some(question) = &node.decision {
                marks.many += 1;
                if marks.many <= most.decisions {
                    marks.decisions.push(Marked {
                        question: question.to_string(),
                        options: Vec::new(),
                        offers: 0,
                    });
                }
            }
            if let Some(option) = &node.option {
                if marks.many == 0 {
                    marks.strays += 1;
                } else if marks.many <= most.decisions
                    && let Some(decision) = marks.decisions.last_mut()
                {
                    decision.offers += 1;
                    if decision.offers <= most.options {
                        decision.options.push(option.to_string());
                    }
                }
            }
        }
        Ok(marks)
    }

    fn parse_error(&self, _: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        self.document.clone()
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> ExpandedName<'a> {
        target.of.name.expanded()
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Handle {
        let mut nodes = self.nodes.borrow_mut();
        let kept = flags.template.then(|| nodes.add(Node::default()));
        let decision = nodes.mark(&attrs, "data-decision");
        let option = nodes.mark(&attrs, "data-option");
        let at = nodes.add(Node {
            kept,
            decision,
            option,
            ..Node::default()
        });
        let holds_html = flags.mathml_annotation_xml_integration_point;
        let of = Rc::new(Named { name, holds_html });
        Handle { at, of }
    }

    fn create_comment(&self, _: StrTendril) -> Handle {
        self.nothing()
    }

    fn create_pi(&self, _: StrTendril, _: StrTendril) -> Handle {
        self.nothing()
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        if let NodeOrText::AppendNode(child) = child {
            self.nodes.borrow_mut().put(child.at, parent.at, None);
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        prev_element: &Handle,
        child: NodeOrText<Handle>,
    ) {
        let stands = |nodes: &Nodes| nodes.get(element.at).is_some_and(|n| n.parent.is_some());
        if stands(&self.nodes.borrow()) {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    /// A template's own nodes nest as deep as if they stood in it.
    fn get_template_contents(&self, target: &Handle) -> Handle {
        let mut nodes = self.nodes.borrow_mut();
        let Some(&Node {
            kept: Some(at),
            depth,
            ..
        }) = nodes.get(target.at)
        else {
            return self.nothing();
        };
        nodes.change(Some(at), |node| node.depth = depth);
        let of = Rc::clone(&self.document.of);
        Handle { at, of }
    }

    fn same_node(&self, x: &Handle, y: &Handle) -> bool {
        x.at == y.at
    }

    fn set_quirks_mode(&self, _: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Handle, new_node: NodeOrText<Handle>) {
        let NodeOrText::AppendNode(new) = new_node else {
            return;
        };
        let mut nodes = self.nodes.borrow_mut();
        if let Some(parent) = nodes.get(sibling.at).and_then(|node| node.parent) {
            nodes.put(new.at, parent, Some(sibling.at));
        }
    }

    fn add_attrs_if_missing(&self, target: &Handle, attrs: Vec<Attribute>) {
        let mut nodes = self.nodes.borrow_mut();
        let decision = nodes.mark(&attrs, "data-decision");
        let option = nodes.mark(&attrs, "data-option");
        nodes.change(Some(target.at), |node| {
            node.decision = node.decision.take().or(decision);
            node.option = node.option.take().or(option);
        });
    }

    fn remove_from_parent(&self, target: &Handle) {
        self.nodes.borrow_mut().take_out(target.at);
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        let mut nodes = self.nodes.borrow_mut();
        while let Some(child) = nodes.get(node.at).and_then(|node| node.first) {
            nodes.put(child, new_parent.at, None);
        }
    }

    fn is_mathml_annotation_xml_integration_point(&self, handle: &Handle) -> bool {
        handle.of.holds_html
    }
}
