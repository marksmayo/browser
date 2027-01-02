//! Windows of other origins that are further off than the page around a frame or the page in one: how scripts
//! reach them (`frames[1]`, `parent.frames.ads`, `e.source` of a message from far below), what they see of
//! them, and the one list of places that a page and all its frames go back and on in. This belongs to `apart.rs`.
//!
//! No page knows more of another than its way there. What is sent goes that way from page to page, and the
//! way back is found as it goes.

use super::*;

/// The way from a page to a window: so many documents up, and then down through the frames of these elements,
/// each an element of the page that is come to.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Way {
    pub up: usize,
    pub down: Vec<NodeId>,
}

/// The frames in a document, in its order, with their names.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Tree(pub Vec<(NodeId, String, Tree)>);

impl Tree {
    fn at(&self, down: &[NodeId]) -> Option<&Tree> {
        match down.split_first() {
            None => Some(self),
            Some((first, rest)) => self.find(*first)?.at(rest),
        }
    }

    /// What is in the frame of an element, which may be one in a document further in that the page holds too.
    fn find(&self, el: NodeId) -> Option<&Tree> {
        self.0.iter().find(|k| k.0 == el).map(|k| &k.2).or_else(|| self.0.iter().find_map(|k| k.2.find(el)))
    }
}

thread_local! {
    /// The frames of this page, as last looked at, and those of each document around it, the nearest first.
    static MINE: RefCell<Tree> = const { RefCell::new(Tree(Vec::new())) };
    static AROUND: RefCell<Vec<Tree>> = const { RefCell::new(Vec::new()) };
    static PATH: RefCell<Vec<NodeId>> = const { RefCell::new(Vec::new()) };
    /// Frames have come or gone since.
    static STALE: Cell<bool> = const { Cell::new(false) };
    /// How many places there are to go back and on among, as the outermost page has it.
    static PLACES: Cell<usize> = const { Cell::new(1) };
    /// Where the page's scripts last sent it is to stand in place of where it is.
    static REPLACES: Cell<bool> = const { Cell::new(false) };
    /// What the page about to be started in the frame of an element had as its `history.state` when it was left.
    static LEFT: RefCell<Option<(NodeId, String)>> = const { RefCell::new(None) };
}

pub fn replaces(yes: bool) {
    REPLACES.set(yes);
}

pub fn taken_replaces() -> bool {
    REPLACES.take()
}

pub fn left(el: NodeId, state: String) {
    LEFT.set(Some((el, state)));
}

pub(super) fn taken_left(el: NodeId) -> Option<String> {
    LEFT.take().filter(|l| l.0 == el).map(|l| l.1)
}

/// A new page on this thread.
pub(super) fn new_page() {
    MINE.take();
    STALE.set(framed());
}

pub fn stale() {
    STALE.set(true);
}

pub fn places() -> usize {
    PLACES.get()
}

pub fn set_places(n: usize) {
    if PLACES.replace(n) != n {
        STALE.set(true);
    }
}

pub fn set_path(path: Vec<NodeId>) {
    PATH.set(path);
}

/// What the page around this one says of the windows there.
pub fn set_around(trees: Vec<Tree>, places: usize) {
    AROUND.set(trees);
    PLACES.set(places);
    STALE.set(true);
}

/// The documents from the one that an element is in up to the page.
fn holders(dom: &Dom, el: NodeId) -> Vec<NodeId> {
    let mut out = vec![dom.top(el)];
    while let Some(&f) = dom.frames.get(&out[out.len() - 1]).filter(|_| out.len() < 64) {
        out.push(dom.top(f));
    }
    out
}

fn tree(dom: &Dom, doc: NodeId, kids: &HashMap<NodeId, Kid>) -> Tree {
    let docs: Vec<(NodeId, NodeId)> = dom.frames.iter().map(|(&d, &el)| (el, d)).collect();
    let mut out = Vec::new();
    for el in dom.descendants(doc) {
        let Some(e) = dom.element(el).filter(|e| matches!(e.tag.as_str(), "iframe" | "object" | "embed")) else { continue };
        let inner = match (kids.get(&el), docs.iter().find(|d| d.0 == el)) {
            (Some(k), _) => k.tree.clone(),
            (None, Some(d)) => tree(dom, d.1, kids),
            (None, None) if e.tag == "iframe" => Tree::default(),
            _ => continue,
        };
        out.push((el, e.attr("name").unwrap_or("").to_string(), inner));
    }
    Tree(out)
}

/// Tell the pages around and below of the frames there are, if that has changed.
pub(super) fn tell(dom: &Dom, a: &mut Apart) {
    if !STALE.replace(false) {
        return;
    }
    let mine = tree(dom, Dom::ROOT, &a.kids);
    if MINE.with(|m| *m.borrow() != mine) {
        MINE.set(mine.clone());
        if framed() {
            UPS.with(|u| u.borrow_mut().push(Up::Frames(mine)));
        }
    }
    for (&el, kid) in &a.kids {
        kid.remote.send(Cmd::Far(Down::Around(trees(dom, el, &a.kids), PLACES.get())));
    }
}

fn trees(dom: &Dom, el: NodeId, kids: &HashMap<NodeId, Kid>) -> Vec<Tree> {
    let mut out: Vec<Tree> = holders(dom, el).into_iter().map(|d| tree(dom, d, kids)).collect();
    out.extend(AROUND.with(|a| a.borrow().clone()));
    out
}

/// The elements of the frames that one is in, from the outermost page down to itself.
pub(super) fn path(dom: &Dom, el: NodeId) -> Vec<NodeId> {
    let mut out = PATH.with(|p| p.borrow().clone());
    out.extend(holders(dom, el).iter().rev().filter_map(|d| dom.frames.get(d)));
    out.push(el);
    out
}

/// So they are for the page of this thread.
pub fn here() -> Vec<NodeId> {
    PATH.with(|p| p.borrow().clone())
}

/// What the page in the frame of an element is told of what is around it.
pub(super) fn around(dom: &Dom, el: NodeId) -> (Vec<Tree>, usize) {
    (APART.with(|a| trees(dom, el, &a.borrow().kids)), PLACES.get())
}

/// The frames in a document here: their elements and names.
pub fn listed(dom: &Dom, doc: NodeId) -> Vec<(NodeId, String)> {
    APART.with(|a| tree(dom, doc, &a.borrow().kids)).0.into_iter().map(|k| (k.0, k.1)).collect()
}

/// The frames in a window: their elements and names.
pub fn inner(way: &Way) -> Vec<(NodeId, String)> {
    let of = |t: &Tree| t.at(&way.down).map_or(Vec::new(), |t| t.0.iter().map(|k| (k.0, k.1.clone())).collect());
    match way.up {
        0 => MINE.with(|m| of(&m.borrow())),
        n => AROUND.with(|a| a.borrow().get(n - 1).map_or(Vec::new(), of)),
    }
}

/// What is sent on its way down.
pub(super) enum Load {
    Post { data: Message, origin: String, target: String, from: Way },
    Go(Url, Option<Along>),
}

/// Is a message for that target one for documents of this origin?
pub fn meant(target: &str, origin: &str) -> bool {
    target == "*" || (target == origin && origin != "null")
}

/// Hand something down to the window in a frame, or in one that is in that. `mine` is the origin of this page's documents.
pub(super) fn down(dom: &Dom, a: &mut Apart, mine: &str, way: &[NodeId], what: Load) {
    for (i, el) in way.iter().enumerate() {
        let last = i + 1 == way.len();
        if let Load::Go(url, body) = &what {
            if last {
                return a.news.push_back(News::Go(*el, url.clone(), body.clone()));
            }
        }
        if let Some(kid) = a.kids.get_mut(el) {
            let to = way[i + 1..].to_vec();
            kid.remote.send(Cmd::Far(match what {
                Load::Post { data, origin, target, mut from } => {
                    kid.owed += 1;
                    from.up += holders(dom, *el).len();
                    Down::Post { data, origin, target, to, from }
                }
                Load::Go(url, body) => Down::Go(url, to, body),
            }));
            return;
        }
        if !last {
            continue;
        }
        if let (Load::Post { data, origin, target, from }, Some((&doc, _))) = (what, dom.frames.iter().find(|f| f.1 == el)) {
            if meant(&target, mine) && a.news.len() < 4096 {
                a.news.push_back(News::Message { doc, data, origin, from });
            }
        }
        return;
    }
}

/// Something from the page in the frame of `el` is for a window that is so many documents up from it. Answers
/// where the page itself is to go, if that is what is asked.
pub(super) fn up(dom: &Dom, a: &mut Apart, mine: &str, el: NodeId, mut to: Way, what: Load) -> Option<(Url, Option<Along>)> {
    let around = holders(dom, el);
    if to.up > around.len() {
        to.up -= around.len();
        if framed() {
            UPS.with(|u| u.borrow_mut().push(match what {
                Load::Post { data, origin, target, from } => Up::Post { data, origin, target, to, from: from.down },
                Load::Go(url, body) => Up::Go { url, to, body },
            }));
        }
        return None;
    }
    let doc = around[to.up.max(1) - 1];
    if !to.down.is_empty() {
        down(dom, a, mine, &to.down, what);
        return None;
    }
    match what {
        Load::Post { data, origin, target, from } => {
            if meant(&target, mine) && a.news.len() < 4096 {
                a.news.push_back(News::Message { doc, data, origin, from });
            }
            None
        }
        Load::Go(url, body) => match dom.frames.get(&doc) {
            Some(&f) => {
                a.news.push_back(News::Go(f, url, body));
                None
            }
            None => Some((url, body)),
        },
    }
}

/// A script here sends a message; `by` is the element of the frame its document is in, if that is not the page.
pub fn post(dom: &Dom, mine: &str, by: Option<NodeId>, to: Way, data: Message, target: String) {
    let from = Way { up: 0, down: by.into_iter().collect() };
    let origin = mine.to_string();
    if to.up == 0 {
        APART.with(|a| down(dom, &mut a.borrow_mut(), mine, &to.down, Load::Post { data, origin, target, from }));
    } else if framed() {
        UPS.with(|u| u.borrow_mut().push(Up::Post { data, origin, target, to, from: from.down }));
    }
}

/// A message from around this page, or something to go to, is for a frame in it.
pub fn pass_down(dom: &Dom, mine: &str, to: &[NodeId], what: Result<(Message, String, String, Way), (Url, Option<Along>)>) {
    let what = match what {
        Ok((data, origin, target, from)) => Load::Post { data, origin, target, from },
        Err((url, body)) => Load::Go(url, body),
    };
    APART.with(|a| down(dom, &mut a.borrow_mut(), mine, to, what));
}

/// A script or a link of this page, which is at `from`, sends a window elsewhere that is neither the page's own nor in
/// a frame of its own. May it? The outermost window goes for one of its origin, and for one that the user has just acted
/// on; any other only for one of the origin of something around it, or of its own if it is around this page.
pub fn go(url: Url, to: Way, from: &Url, body: Option<Along>) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let body = body.or_else(|| Some((None, asker(from))));
    if to.up == 0 {
        UPS_DOWN.with(|d| d.borrow_mut().push((url, to.down, body)));
        return true;
    }
    let Some(list) = above().filter(|l| to.up <= l.len()) else { return false };
    let top = to.up == list.len() && to.down.is_empty();
    let own = list[to.up - 1..].iter().any(|h| crate::sandbox::own(from, h));
    let may = match AWAY.get() {
        Away::Usual => own || (top && lately()),
        // A sandbox lets go of the outermost page at most, not of one between, nor of what is beside it.
        _ if !top => false,
        Away::Acted => lately(),
        Away::Free => true,
        Away::Never => false,
    };
    if may {
        UPS.with(|u| u.borrow_mut().push(Up::Go { url, to, body }));
    }
    may
}

thread_local!(static UPS_DOWN: RefCell<Vec<(Url, Vec<NodeId>, Option<Along>)>> = const { RefCell::new(Vec::new()) });

/// See to what scripts here sent to go in frames of frames.
pub(super) fn downs(dom: &Dom, a: &mut Apart, mine: &str) {
    for (url, way, body) in UPS_DOWN.take() {
        down(dom, a, mine, &way, Load::Go(url, body));
    }
}
