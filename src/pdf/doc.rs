//! A PDF document: its pages (PDF 32000-1, 7.7.3), what it is called, where its links and its
//! outline lead (12.3), and which of its layers are hidden (8.11).

use super::file::File;
use super::font::Font;
use super::form::{Form, Value};
use super::object::{text, Dict, Obj};
use crate::map::{HashMap, HashSet};
use crate::vector::Mat;
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

/// The most pages a document is taken to have.
const MOST_PAGES: usize = 200_000;

pub struct PageInfo {
    pub dict: Rc<Dict>,
    /// The resources it has or was left by the nodes above it.
    pub resources: Obj,
    /// The part of it that is shown: left, bottom, right, top, in its own units.
    pub area: [f32; 4],
    /// Quarter turns clockwise.
    pub turns: u8,
    /// Points to one of its units.
    pub unit: f32,
}

impl PageInfo {
    /// How wide and high it is shown, in points.
    pub fn size(&self) -> (f32, f32) {
        let (w, h) = ((self.area[2] - self.area[0]) * self.unit, (self.area[3] - self.area[1]) * self.unit);
        if self.turns % 2 == 1 { (h, w) } else { (w, h) }
    }

    /// From the page's own space to pixels from its top left corner, at `scale` pixels to a point.
    pub fn matrix(&self, scale: f32) -> Mat {
        let s = scale * self.unit;
        let [x0, y0, x1, y1] = self.area;
        match self.turns % 4 {
            0 => Mat { a: s, b: 0.0, c: 0.0, d: -s, e: -x0 * s, f: y1 * s },
            1 => Mat { a: 0.0, b: s, c: s, d: 0.0, e: -y0 * s, f: -x0 * s },
            2 => Mat { a: -s, b: 0.0, c: 0.0, d: s, e: x1 * s, f: -y0 * s },
            _ => Mat { a: 0.0, b: -s, c: -s, d: 0.0, e: y1 * s, f: x1 * s },
        }
    }
}

/// The address of a link, if it is one to go to. The viewer's page is of the site the file came from,
/// so a script in a link would act as that site. What is not written into the page is taken out before
/// the address is judged: `java<tab>script:` is one too.
fn safe(uri: &str) -> Option<String> {
    let uri: String = uri.chars().filter(|&c| !c.is_control() && c != '\u{FFFD}' && c != '\u{FEFF}').collect();
    let uri = uri.trim();
    let may = match url::Url::parse(uri) {
        Ok(u) => matches!(u.scheme(), "http" | "https" | "ftp" | "mailto" | "tel"),
        Err(e) => e == url::ParseError::RelativeUrlWithoutBase,
    };
    (may && !uri.is_empty()).then(|| uri.to_string())
}

/// Where a link or an outline entry leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Uri(String),
    /// A page, counted from nought, and how far down it in points, if said.
    Page(usize, Option<f32>),
}

pub struct Link {
    /// Left, top, right, bottom, in points from the top left of the page as shown.
    pub rect: [f32; 4],
    pub target: Target,
}

pub struct Entry {
    pub title: String,
    pub target: Option<Target>,
    pub depth: usize,
}

pub enum Problem {
    /// It opens only with a password.
    Locked,
    Broken(String),
}

pub struct Doc {
    pub file: File,
    pub pages: Vec<PageInfo>,
    /// Which page each page object is.
    by_object: HashMap<u32, usize>,
    pub title: Option<String>,
    /// The layers that are switched off.
    hidden: HashSet<u32>,
    fonts: RefCell<HashMap<u32, Rc<Font>>>,
    pub(super) form: OnceCell<Form>,
    /// What was filled into its fields, where that is not what the file says.
    pub(super) filled: RefCell<HashMap<usize, Value>>,
    /// The font for text whose own font is missing or cannot show it.
    pub(super) plain: OnceCell<Rc<Font>>,
}

#[derive(Clone)]
struct Inherited {
    resources: Obj,
    media: Obj,
    crop: Obj,
    rotate: Obj,
}

pub(super) fn rect(o: &Obj) -> Option<[f32; 4]> {
    let n = o.nums();
    (n.len() == 4 && n.iter().all(|v| v.is_finite())).then(|| [n[0].min(n[2]), n[1].min(n[3]), n[0].max(n[2]), n[1].max(n[3])])
}

impl Doc {
    pub fn open(data: Vec<u8>) -> Result<Doc, Problem> {
        Doc::open_with(data, b"")
    }

    pub fn open_with(data: Vec<u8>, password: &[u8]) -> Result<Doc, Problem> {
        let file = File::open_with(data, password).map_err(Problem::Broken)?;
        if file.locked {
            return Err(Problem::Locked);
        }
        let root = file.root();
        let Some(root) = root.dict() else { return Err(Problem::Broken("it has no catalogue".into())) };
        let mut doc = Doc { pages: Vec::new(), by_object: HashMap::default(), title: None, hidden: HashSet::default(), fonts: RefCell::new(HashMap::default()), form: OnceCell::new(), filled: RefCell::new(HashMap::default()), plain: OnceCell::new(), file };
        doc.read_pages(root);
        if doc.pages.is_empty() {
            return Err(Problem::Broken("it has no pages".into()));
        }
        let info = doc.file.at(&doc.file.trailer, "Info");
        doc.title = info.dict().and_then(|d| doc.file.at(d, "Title").bytes().map(text)).map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty());
        doc.read_layers(root);
        Ok(doc)
    }

    /// Printing it, and filling in its form.
    pub const PRINT: i64 = 1 << 2;
    pub const FILL: i64 = 1 << 3 | 1 << 5 | 1 << 8;

    /// Does the file let whoever opened it do this (7.6.3.2)? Any of the bits given will do.
    pub fn allows(&self, what: i64) -> bool {
        self.file.crypt.as_ref().is_none_or(|c| c.allowed & what != 0)
    }

    /// The object a page is, if it is one.
    pub fn page_object(&self, page: usize) -> Option<u32> {
        self.by_object.iter().find(|p| *p.1 == page).map(|p| *p.0)
    }

    /// The objects all the pages are.
    pub fn page_objects(&self) -> Vec<u32> {
        self.by_object.keys().copied().collect()
    }

    /// Walk the tree of pages, handing down what its nodes leave to the pages under them.
    fn read_pages(&mut self, root: &Dict) {
        let Some(top) = root.get("Pages") else { return };
        let none = Inherited { resources: Obj::Null, media: Obj::Null, crop: Obj::Null, rotate: Obj::Null };
        let mut todo = vec![(top.clone(), none, 0usize)];
        let mut seen: HashSet<u32> = HashSet::default();
        let mut visits = 0usize;
        while let Some((node, mut left, depth)) = todo.pop() {
            visits += 1;
            if self.pages.len() >= MOST_PAGES || visits > MOST_PAGES * 2 {
                break;
            }
            let number = match node {
                Obj::Ref(n, _) => {
                    // A node met twice is a tree that goes round: it is taken once.
                    if !seen.insert(n) {
                        continue;
                    }
                    Some(n)
                }
                _ => None,
            };
            let Obj::Dict(d) = self.file.resolve(&node) else { continue };
            let take = |key: &str, slot: &mut Obj| {
                if let Some(v) = d.get(key).map(|o| self.file.resolve(o)).filter(|o| !o.is_null()) {
                    // The numbers of a box may each be somewhere else.
                    *slot = match &v {
                        Obj::Array(a) if a.len() == 4 => Obj::Array(a.iter().map(|o| self.file.resolve(o)).collect::<Vec<_>>().into()),
                        _ => v,
                    };
                }
            };
            take("Resources", &mut left.resources);
            take("MediaBox", &mut left.media);
            take("CropBox", &mut left.crop);
            take("Rotate", &mut left.rotate);
            let kids = self.file.at(&d, "Kids");
            if let (Some(kids), false) = (kids.array(), d.is("Type", "Page")) {
                if depth < 64 {
                    todo.extend(kids.iter().rev().map(|k| (k.clone(), left.clone(), depth + 1)));
                }
                continue;
            }
            let media = rect(&left.media).filter(|r| r[2] - r[0] >= 1.0 && r[3] - r[1] >= 1.0).unwrap_or([0.0, 0.0, 612.0, 792.0]);
            let crop = rect(&left.crop).map(|c| [c[0].max(media[0]), c[1].max(media[1]), c[2].min(media[2]), c[3].min(media[3])]);
            let area = crop.filter(|r| r[2] - r[0] >= 1.0 && r[3] - r[1] >= 1.0).unwrap_or(media);
            let turns = (left.rotate.num().unwrap_or(0.0) / 90.0).round().rem_euclid(4.0) as u8;
            let unit = self.file.at(&d, "UserUnit").num().filter(|u| u.is_finite() && *u > 0.0).unwrap_or(1.0).min(1000.0);
            if let Some(n) = number {
                self.by_object.insert(n, self.pages.len());
            }
            self.pages.push(PageInfo { dict: d, resources: left.resources, area, turns, unit });
        }
    }

    /// The layers switched off when the document opens (8.11.4.3).
    fn read_layers(&mut self, root: &Dict) {
        let props = self.file.at(root, "OCProperties");
        let Some(props) = props.dict() else { return };
        let config = self.file.at(props, "D");
        let Some(config) = config.dict() else { return };
        let numbers = |o: Obj| -> Vec<u32> { o.array().unwrap_or(&[]).iter().filter_map(|o| if let Obj::Ref(n, _) = o { Some(*n) } else { None }).collect() };
        if self.file.at(config, "BaseState").name() == Some("OFF") {
            self.hidden.extend(numbers(self.file.at(props, "OCGs")));
            for n in numbers(self.file.at(config, "ON")) {
                self.hidden.remove(&n);
            }
        }
        self.hidden.extend(numbers(self.file.at(config, "OFF")));
    }

    /// Is what belongs to this layer, or to this rule over layers, hidden (8.11.2)?
    pub fn hidden(&self, oc: &Obj) -> bool {
        if self.hidden.is_empty() {
            return false;
        }
        if let Obj::Ref(n, _) = oc {
            if self.hidden.contains(n) {
                return true;
            }
        }
        let Obj::Dict(d) = self.file.resolve(oc) else { return false };
        if !d.is("Type", "OCMD") {
            return false;
        }
        let groups: Vec<bool> = match d.get("OCGs") {
            Some(Obj::Ref(n, _)) if !matches!(self.file.get(*n), Obj::Array(_)) => vec![self.hidden.contains(n)],
            Some(other) => self.file.resolve(other).array().unwrap_or(&[]).iter().map(|o| matches!(o, Obj::Ref(n, _) if self.hidden.contains(n))).collect(),
            None => Vec::new(),
        };
        if groups.is_empty() {
            return false;
        }
        match self.file.at(&d, "P").name().unwrap_or("AnyOn") {
            "AllOn" => groups.iter().any(|h| *h),
            "AnyOff" => !groups.iter().any(|h| *h),
            "AllOff" => !groups.iter().all(|h| *h),
            _ => groups.iter().all(|h| *h),
        }
    }

    /// The font an entry of a resource dictionary names, read once.
    pub fn font(&self, o: &Obj) -> Option<Rc<Font>> {
        let key = if let Obj::Ref(n, _) = o { Some(*n) } else { None };
        if let Some(known) = key.and_then(|k| self.fonts.borrow().get(&k).cloned()) {
            return Some(known);
        }
        let d = self.file.resolve(o);
        let font = Rc::new(Font::load(&self.file, d.dict()?));
        if let Some(k) = key {
            self.fonts.borrow_mut().insert(k, font.clone());
        }
        Some(font)
    }

    /// Where a destination leads (12.3.2): one written out, or one known by a name.
    pub fn destination(&self, dest: &Obj) -> Option<Target> {
        let mut dest = self.file.resolve(dest);
        for _ in 0..4 {
            dest = match dest {
                Obj::Name(n) => {
                    let all = self.file.at(self.file.root().dict()?, "Dests");
                    self.file.at(all.dict()?, &n)
                }
                Obj::Str(s) => {
                    let names = self.file.at(self.file.root().dict()?, "Names");
                    let tree = self.file.at(names.dict()?, "Dests");
                    self.in_tree(&tree, &s, 0)?
                }
                Obj::Dict(d) => self.file.at(&d, "D"),
                other => {
                    dest = other;
                    break;
                }
            };
        }
        let a = dest.array()?;
        let page = match a.first()? {
            Obj::Ref(n, _) => *self.by_object.get(n)?,
            other => usize::try_from(self.file.resolve(other).int()?).ok().filter(|p| *p < self.pages.len())?,
        };
        let num = |i: usize| a.get(i).and_then(|o| self.file.resolve(o).num());
        // How far up the page, for the kinds that say: turned into how far down it as shown.
        let top = match a.get(1).and_then(|o| o.name()) {
            Some("XYZ") => num(3),
            Some("FitH" | "FitBH") => num(2),
            Some("FitR") => num(5),
            _ => None,
        };
        let info = &self.pages[page];
        let down = top.filter(|_| info.turns == 0).map(|y| ((info.area[3] - y) * info.unit).clamp(0.0, info.size().1));
        Some(Target::Page(page, down))
    }

    /// Look a key up in a name tree (7.9.6).
    fn in_tree(&self, node: &Obj, key: &[u8], depth: usize) -> Option<Obj> {
        let d = node.dict()?;
        if depth > 32 {
            return None;
        }
        let names = self.file.at(d, "Names");
        if let Some(pairs) = names.array() {
            for p in pairs.chunks_exact(2) {
                if self.file.resolve(&p[0]).bytes() == Some(key) {
                    return Some(self.file.resolve(&p[1]));
                }
            }
        }
        let kids = self.file.at(d, "Kids");
        for kid in kids.array()?.iter().take(100_000) {
            let kid = self.file.resolve(kid);
            let limits = kid.dict().map(|k| self.file.at(k, "Limits"));
            let within = match limits.as_ref().and_then(|l| l.array()) {
                Some([lo, hi]) => self.file.resolve(lo).bytes().is_none_or(|lo| lo <= key) && self.file.resolve(hi).bytes().is_none_or(|hi| key <= hi),
                _ => true,
            };
            if within {
                if let Some(found) = self.in_tree(&kid, key, depth + 1) {
                    return Some(found);
                }
            }
        }
        None
    }

    /// Where an action leads (12.6.4): to an address, or to a place in this document.
    pub(super) fn action(&self, d: &Dict) -> Option<Target> {
        if let Some(dest) = d.get("Dest") {
            return self.destination(dest);
        }
        let action = self.file.at(d, "A");
        let action = action.dict()?;
        match self.file.at(action, "S").name()? {
            "URI" => {
                let uri = text(self.file.at(action, "URI").bytes()?);
                safe(&uri).map(Target::Uri)
            }
            "GoTo" => self.destination(action.get("D")?),
            _ => None,
        }
    }

    /// The links on a page (12.5.6.5).
    pub fn links(&self, page: usize) -> Vec<Link> {
        let Some(info) = self.pages.get(page) else { return Vec::new() };
        let annots = self.file.at(&info.dict, "Annots");
        let to = info.matrix(1.0);
        let mut out = Vec::new();
        for a in annots.array().unwrap_or(&[]).iter().take(10_000) {
            let Obj::Dict(a) = self.file.resolve(a) else { continue };
            if self.file.at(&a, "Subtype").name() != Some("Link") {
                continue;
            }
            let (Some(r), Some(target)) = (rect(&self.file.at(&a, "Rect")), self.action(&a)) else { continue };
            let (p, q) = (to.apply((r[0], r[1])), to.apply((r[2], r[3])));
            out.push(Link { rect: [p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1)], target });
        }
        out
    }

    /// The outline (12.3.3), each entry with how deep it lies.
    pub fn outline(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        let Obj::Dict(root) = self.file.root() else { return out };
        let top = self.file.at(&root, "Outlines");
        let Some(top) = top.dict() else { return out };
        let mut seen: HashSet<u32> = HashSet::default();
        let mut todo: Vec<(Obj, usize)> = top.get("First").map(|f| (f.clone(), 0)).into_iter().collect();
        while let Some((item, depth)) = todo.pop() {
            if out.len() >= 5000 {
                break;
            }
            if let Obj::Ref(n, _) = item {
                if !seen.insert(n) {
                    continue;
                }
            }
            let Obj::Dict(d) = self.file.resolve(&item) else { continue };
            let title = self.file.at(&d, "Title").bytes().map(text).unwrap_or_default();
            out.push(Entry { title: title.split_whitespace().collect::<Vec<_>>().join(" "), target: self.action(&d), depth });
            // What comes after it waits while what lies under it is gone through.
            if let Some(next) = d.get("Next") {
                todo.push((next.clone(), depth));
            }
            if let (Some(first), true) = (d.get("First"), depth < 32) {
                todo.push((first.clone(), depth + 1));
            }
        }
        out
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A file made of the objects given (the first is number 1), with a table and a trailer
    /// naming the first as the catalogue.
    pub fn build(objects: &[Vec<u8>]) -> Vec<u8> {
        build_with(objects, "")
    }

    pub fn build_with(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut at = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            at.push(out.len());
            out.extend(format!("{} 0 obj\n", i + 1).bytes());
            out.extend(o);
            out.extend(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        at.iter().for_each(|a| out.extend(format!("{a:010} 00000 n \n").bytes()));
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R {} >>\nstartxref\n{}\n%%EOF\n", objects.len() + 1, trailer, xref).bytes());
        out
    }

    /// A stream object with the bytes given.
    pub fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
        [format!("<< {} /Length {} >>\nstream\n", dict, data.len()).into_bytes(), data.to_vec(), b"\nendstream".to_vec()].concat()
    }

    fn o(s: &str) -> Vec<u8> {
        s.as_bytes().to_vec()
    }

    #[test]
    fn no_link_is_a_script() {
        for bad in ["javascript:alert(1)", " JavaScript:alert(1)", "java\tscript:alert(1)", "\u{1}javascript:alert(1)", "java\u{FEFF}script:alert(1)", "java\u{FFFD}script:alert(1)", "data:text/html,x", "file:///c:/", "vbscript:x", "about:bookmarks", "blob:x", ""] {
            assert_eq!(super::safe(bad), None, "{bad:?}");
        }
        for good in ["https://example.org/a?b=c#d", "mailto:a@example.org", "other.pdf", "../a/b.html"] {
            assert_eq!(super::safe(good).as_deref(), Some(good));
        }
    }

    #[test]
    fn pages_take_what_the_nodes_above_them_leave() {
        // 7.7.3.4: Resources, MediaBox, CropBox and Rotate are inherited.
        let doc = Doc::open(build_with(
            &[
                o("<< /Type /Catalog /Pages 2 0 R >>"),
                o("<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 3 /MediaBox [0 0 200 400] /Rotate 90 /Resources << /Font << /F1 9 0 R >> >> >>"),
                o("<< /Type /Page /Parent 2 0 R >>"),
                o("<< /Type /Pages /Parent 2 0 R /Kids [5 0 R 6 0 R] /Rotate 0 /CropBox [10 20 110 220] >>"),
                o("<< /Type /Page /Parent 4 0 R /UserUnit 2 >>"),
                o("<< /Type /Page /Parent 4 0 R /MediaBox [0 0 50 60] /Rotate -90 /Resources << >> >>"),
                o("<< /Title (\\376\\377\\000A\\000 \\000t\\000i\\000t\\000l\\000e) >>"),
            ],
            "/Info 7 0 R",
        ))
        .ok()
        .unwrap();
        assert_eq!(doc.title.as_deref(), Some("A title"));
        let p: Vec<_> = doc.pages.iter().map(|p| (p.area, p.turns, p.size(), p.resources.dict().is_some_and(|r| r.has("Font")))).collect();
        assert_eq!(p[0], ([0.0, 0.0, 200.0, 400.0], 1, (400.0, 200.0), true));
        assert_eq!(p[1], ([10.0, 20.0, 110.0, 220.0], 0, (200.0, 400.0), true));
        // A crop box is kept within the page's own media box.
        assert_eq!(p[2], ([10.0, 20.0, 50.0, 60.0], 3, (40.0, 40.0), false));
        // The corners of a page as shown, for each way it is turned.
        let at = |i: usize, x: f32, y: f32| doc.pages[i].matrix(1.0).apply((x, y));
        assert_eq!((at(0, 0.0, 0.0), at(0, 0.0, 400.0), at(0, 200.0, 0.0)), ((0.0, 0.0), (400.0, 0.0), (0.0, 200.0)));
        assert_eq!((at(1, 10.0, 220.0), at(1, 110.0, 20.0)), ((0.0, 0.0), (200.0, 400.0)));
        assert_eq!((at(2, 50.0, 60.0), at(2, 50.0, 20.0), at(2, 10.0, 60.0)), ((0.0, 0.0), (40.0, 0.0), (0.0, 40.0)));
    }

    #[test]
    fn a_tree_of_pages_that_goes_round_ends() {
        let doc = Doc::open(build(&[o("<< /Type /Catalog /Pages 2 0 R >>"), o("<< /Type /Pages /Kids [3 0 R 2 0 R 3 0 R 4 0 R] >>"), o("<< /Type /Page >>"), o("<< /Type /Pages /Kids [2 0 R 4 0 R 5 0 R] >>"), o("<< /Type /Page /Parent 4 0 R >>")])).ok().unwrap();
        assert_eq!(doc.pages.len(), 2);
        // And one with no pages at all is refused, not shown empty.
        assert!(matches!(Doc::open(build(&[o("<< /Type /Catalog /Pages 2 0 R >>"), o("<< /Type /Pages /Kids [2 0 R] >>")])), Err(Problem::Broken(_))));
        assert!(matches!(Doc::open(b"not a pdf at all".to_vec()), Err(Problem::Broken(_))));
    }

    #[test]
    fn links_and_the_outline_lead_to_pages_and_addresses() {
        // 12.3.2, 12.3.3, 12.5.6.5, 12.6.4.
        let doc = Doc::open(build(&[
            o("<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R /Dests << /byname [4 0 R /Fit] >> /Names << /Dests << /Kids [9 0 R] >> >> >>"),
            o("<< /Type /Pages /Kids [3 0 R 4 0 R] /MediaBox [0 0 200 400] >>"),
            o("<< /Type /Page /Annots [5 0 R << /Subtype /Link /Rect [0 0 10 10] /A << /S /URI /URI (https://example.org/a) >> >> << /Subtype /Link /Rect [0 0 1 1] /A << /S /URI /URI (javascript:alert(1)) >> >> << /Subtype /Link /Rect [5 5 6 6] /Dest (deep) >> << /Subtype /Link /Rect [1 1 2 2] /A << /S /JavaScript /JS (app.alert(1)) >> >> << /Subtype /Text /Rect [0 0 5 5] >>] >>"),
            o("<< /Type /Page >>"),
            o("<< /Subtype /Link /Rect [20 300 120 350] /Dest [4 0 R /XYZ 0 250 null] >>"),
            o("<< /Type /Outlines /First 7 0 R >>"),
            o("<< /Title (One) /Dest /byname /Next 8 0 R /First 8 0 R >>"),
            o("<< /Title (Two) /A << /S /GoTo /D [3 0 R /FitH 100] >> /Next 7 0 R >>"),
            o("<< /Limits [(a) (m)] /Names [(deep) << /D [4 0 R /XYZ null 400 0] >>] >>"),
        ]))
        .ok()
        .unwrap();
        let links = doc.links(0);
        assert_eq!(links.len(), 3, "addresses that are scripts, and actions that run them, are no links");
        assert_eq!((links[0].rect, &links[0].target), ([20.0, 50.0, 120.0, 100.0], &Target::Page(1, Some(150.0))));
        assert_eq!(links[1].target, Target::Uri("https://example.org/a".into()));
        assert_eq!(links[2].target, Target::Page(1, Some(0.0)));
        let outline: Vec<_> = doc.outline().into_iter().map(|e| (e.title, e.target, e.depth)).collect();
        assert_eq!(outline, [("One".into(), Some(Target::Page(1, None)), 0), ("Two".into(), Some(Target::Page(0, Some(300.0))), 1)], "an outline that goes round ends");
    }

    #[test]
    fn layers_switched_off_are_hidden() {
        // 8.11.4.3.
        let doc = Doc::open(build(&[
            o("<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [4 0 R 5 0 R] /D << /OFF [5 0 R] >> >> >>"),
            o("<< /Type /Pages /Kids [3 0 R] >>"),
            o("<< /Type /Page >>"),
            o("<< /Type /OCG /Name (shown) >>"),
            o("<< /Type /OCG /Name (hidden) >>"),
            o("<< /Type /OCMD /OCGs [4 0 R 5 0 R] >>"),
            o("<< /Type /OCMD /OCGs [4 0 R 5 0 R] /P /AllOn >>"),
        ]))
        .ok()
        .unwrap();
        let hidden = |n: u32| doc.hidden(&Obj::Ref(n, 0));
        assert_eq!((hidden(4), hidden(5), hidden(6), hidden(7)), (false, true, false, true));
    }
}
