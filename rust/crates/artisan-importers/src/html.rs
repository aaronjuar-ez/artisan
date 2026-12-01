//! A small DOM over `scraper`, with the XPath-style lookups the RoastLog and
//! RoastPATH importers use (`following::td[1]`, `normalize-space(text())`, ...).
//!
//! Nodes are stored in document order, so a node's descendants are the index
//! range `i+1..=end` and the `following` axis is everything after `end`.

use std::collections::HashMap;

use scraper::{Html, Node};

pub(crate) struct Dom {
    nodes: Vec<DomNode>,
}

struct DomNode {
    parent: Option<usize>,
    name: Option<String>,
    attrs: Vec<(String, String)>,
    text: Option<String>,
    children: Vec<usize>,
    end: usize,
}

impl Dom {
    pub fn parse(page: &str) -> Dom {
        let doc = Html::parse_document(page);
        let mut ids = HashMap::new();
        let mut nodes: Vec<DomNode> = Vec::new();
        let mut parents: Vec<Option<usize>> = Vec::new();
        for (idx, n) in doc.tree.root().descendants().enumerate() {
            ids.insert(n.id(), idx);
            let (name, attrs, text) = match n.value() {
                Node::Element(e) => (
                    Some(e.name().to_owned()),
                    e.attrs().map(|(k, v)| (k.to_owned(), v.to_owned())).collect(),
                    None,
                ),
                Node::Text(t) => (None, Vec::new(), Some(t.text.to_string())),
                _ => (None, Vec::new(), None),
            };
            let size = n.descendants().count();
            let parent = n.parent().and_then(|p| ids.get(&p.id()).copied());
            parents.push(parent);
            nodes.push(DomNode { parent, name, attrs, text, children: Vec::new(), end: idx + size - 1 });
        }
        for (i, parent) in parents.iter().enumerate() {
            if let Some(p) = parent {
                nodes[*p].children.push(i);
            }
        }
        Dom { nodes }
    }

    /// All element indexes, in document order (`//*`).
    pub fn all_elements(&self) -> Vec<usize> {
        (0..self.nodes.len()).filter(|&i| self.nodes[i].name.is_some()).collect()
    }

    pub fn parent(&self, i: usize) -> Option<usize> {
        self.nodes[i].parent
    }

    pub fn name_of(&self, i: usize) -> Option<&str> {
        self.nodes[i].name.as_deref()
    }

    /// Element indexes with the given local name, in document order.
    pub fn elements(&self, name: &str) -> Vec<usize> {
        (0..self.nodes.len()).filter(|&i| self.name_is(i, name)).collect()
    }

    /// Earlier siblings of `i` with the given name (`preceding-sibling::name`).
    pub fn preceding_siblings(&self, i: usize, name: &str) -> usize {
        match self.parent(i) {
            Some(p) => self.nodes[p].children.iter().take_while(|&&c| c != i).filter(|&&c| self.name_is(c, name)).count(),
            None => 0,
        }
    }

    fn name_is(&self, i: usize, name: &str) -> bool {
        self.nodes[i].name.as_deref() == Some(name)
    }

    pub fn attr(&self, i: usize, key: &str) -> Option<&str> {
        self.nodes[i].attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// Direct child text nodes, like XPath `text()`.
    pub fn texts(&self, i: usize) -> Vec<&str> {
        self.nodes[i]
            .children
            .iter()
            .filter_map(|&c| self.nodes[c].text.as_deref())
            .collect()
    }

    /// `normalize-space(text())`: the first direct text node, whitespace-normalized.
    pub fn first_text_norm(&self, i: usize) -> String {
        normalize_space(self.texts(i).first().copied().unwrap_or(""))
    }

    /// Direct child elements with the given name, like `tr/td` or `tbody/tr`.
    pub fn child_elements(&self, i: usize, name: &str) -> Vec<usize> {
        self.nodes[i].children.iter().copied().filter(|&c| self.name_is(c, name)).collect()
    }

    /// Element children of any name, like `div/*`.
    pub fn any_child_elements(&self, i: usize) -> Vec<usize> {
        self.nodes[i].children.iter().copied().filter(|&c| self.nodes[c].name.is_some()).collect()
    }

    /// The first element named `name` on the `following` axis of `i`: after `i`
    /// in document order and not inside it. Equivalent to `following::name[1]`.
    pub fn following_element(&self, i: usize, name: &str) -> Option<usize> {
        (self.nodes[i].end + 1..self.nodes.len()).find(|&j| self.name_is(j, name))
    }

    pub fn has_class_exact(&self, i: usize, class: &str) -> bool {
        self.attr(i, "class") == Some(class)
    }

    pub fn class_contains(&self, i: usize, part: &str) -> bool {
        self.attr(i, "class").is_some_and(|c| c.contains(part))
    }

    pub fn id_contains(&self, i: usize, part: &str) -> bool {
        self.attr(i, "id").is_some_and(|c| c.contains(part))
    }
}

/// XPath `normalize-space`: trims and collapses runs of whitespace.
pub(crate) fn normalize_space(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
