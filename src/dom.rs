//! Arena-backed DOM tree.

pub type NodeId = usize;

#[derive(Debug)]
pub enum NodeData {
    Document,
    Doctype(String),
    Element(Element),
    Text(String),
    Comment(String),
}

#[derive(Debug, Default)]
pub struct Element {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    /// Checkedness set by script or user, overriding the `checked` attribute.
    pub checked: Option<bool>,
}

impl Element {
    pub fn new(tag: &str, attrs: Vec<(String, String)>) -> Element {
        let mut e = Element { tag: tag.to_string(), attrs, id: None, classes: Vec::new(), checked: None };
        e.refresh();
        e
    }
    /// Recompute the cached id/class lists from the attribute list.
    pub fn refresh(&mut self) {
        self.id = self.attr("id").map(|s| s.to_string());
        self.classes = self
            .attr("class")
            .map(|c| c.split_ascii_whitespace().map(|s| s.to_string()).collect())
            .unwrap_or_default();
    }
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
pub struct Node {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub data: NodeData,
}

pub struct Dom {
    pub nodes: Vec<Node>,
    pub quirks: bool,
}

impl Dom {
    pub const ROOT: NodeId = 0;

    pub fn new() -> Dom {
        Dom { nodes: vec![Node { parent: None, children: Vec::new(), data: NodeData::Document }], quirks: false }
    }
    pub fn create(&mut self, data: NodeData) -> NodeId {
        self.nodes.push(Node { parent: None, children: Vec::new(), data });
        self.nodes.len() - 1
    }
    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.push(child);
    }
    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.nodes[id].data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }
    pub fn tag(&self, id: NodeId) -> &str {
        self.element(id).map(|e| e.tag.as_str()).unwrap_or("")
    }
    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out);
        out
    }
    fn collect_text(&self, id: NodeId, out: &mut String) {
        match &self.nodes[id].data {
            NodeData::Text(t) => out.push_str(t),
            _ => {
                for &c in &self.nodes[id].children {
                    self.collect_text(c, out);
                }
            }
        }
    }
    /// All element descendants of `id` in document order.
    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack: Vec<NodeId> = self.nodes[id].children.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            out.push(n);
            stack.extend(self.nodes[n].children.iter().rev().copied());
        }
        out
    }
    pub fn find_tag(&self, tag: &str) -> Option<NodeId> {
        self.descendants(Dom::ROOT).into_iter().find(|&n| self.tag(n) == tag)
    }
    /// Nearest ancestor-or-self element with the given tag.
    pub fn closest(&self, mut id: NodeId, tag: &str) -> Option<NodeId> {
        loop {
            if self.tag(id) == tag {
                return Some(id);
            }
            id = self.nodes[id].parent?;
        }
    }
}
