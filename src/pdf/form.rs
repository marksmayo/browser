//! The form of a document (PDF 32000-1, 12.7): its fields, where each is shown, and what has been
//! filled in. Scripts a form brings are never run, and nothing is sent anywhere.

use super::doc::{rect, Doc, Target};
use super::object::{text, Dict, Obj};
use crate::map::{HashMap, HashSet};
use std::rc::Rc;

/// The most places fields are shown at, and the most options all their lists have together.
const MOST_WIDGETS: usize = 20_000;
const MOST_OPTIONS: usize = 100_000;
/// The longest text a field takes.
const LONGEST: usize = 100_000;
/// How many fields may lie within one another.
const DEEPEST: usize = 32;

/// An object by its number and generation.
pub type Id = (u32, u16);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Text,
    /// Boxes to tick: each place the field is shown at may have a state of its own.
    Check,
    Radio,
    Combo,
    List,
    Push,
    Signature,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    /// Which of the places it is shown at are on.
    On(Vec<bool>),
    /// Which options of a list are chosen.
    Picked(Vec<usize>),
}

/// A place on a page where a field is shown.
pub struct Widget {
    /// The object it is; none if it is written into the page's list itself.
    pub id: Option<Id>,
    pub page: usize,
    /// Which of the page's annotations it is.
    pub index: usize,
    pub field: usize,
    /// In the page's own space.
    pub rect: [f32; 4],
    pub dict: Rc<Dict>,
    /// What its state is called when it is on.
    pub on: String,
    /// 12.5.3.
    pub flags: i64,
    /// How its text is set: the operators of `DA`, and the side it keeps to.
    pub da: Rc<Vec<u8>>,
    pub align: i64,
}

pub struct Field {
    /// Its name in full.
    pub name: String,
    /// What it is called to people.
    pub tip: String,
    pub kind: Kind,
    /// 12.7.3.1 and the tables for each kind.
    pub flags: i64,
    pub max: Option<usize>,
    /// What each option is to whoever reads the value, and what is shown for it.
    pub options: Vec<(String, String)>,
    pub widgets: Vec<usize>,
    /// The objects that hold its value.
    pub holders: Vec<Id>,
    /// What the file says it is, and what it goes back to.
    pub given: Value,
    first: Value,
}

impl Field {
    fn flag(&self, bit: u32) -> bool {
        self.flags >> (bit - 1) & 1 != 0
    }
    pub fn fixed(&self) -> bool {
        self.flag(1)
    }
    pub fn required(&self) -> bool {
        self.flag(2)
    }
    pub fn multiline(&self) -> bool {
        self.kind == Kind::Text && self.flag(13)
    }
    pub fn secret(&self) -> bool {
        self.kind == Kind::Text && self.flag(14)
    }
    /// Its characters have a cell each.
    pub fn comb(&self) -> Option<usize> {
        self.max.filter(|&m| m > 0 && self.kind == Kind::Text && self.flag(25) && !self.multiline() && !self.secret())
    }
    /// One of a radio group stays on, once one is.
    fn stays(&self) -> bool {
        self.flag(15)
    }
    /// Those with the same name go on and off together.
    fn unison(&self) -> bool {
        self.kind == Kind::Check || self.flag(26)
    }
    /// Text that is none of the options may be typed.
    pub fn typed(&self) -> bool {
        self.kind == Kind::Combo && self.flag(19)
    }
    pub fn many(&self) -> bool {
        self.kind == Kind::List && self.flag(22)
    }
    /// What is shown for a value of a combo box.
    pub fn shown<'a>(&'a self, value: &'a str) -> &'a str {
        self.options.iter().find(|o| o.0 == value).map_or(value, |o| &o.1)
    }
}

#[derive(Default)]
pub struct Form {
    pub fields: Vec<Field>,
    pub widgets: Vec<Widget>,
    /// Which widget is which annotation of which page.
    places: HashMap<(usize, usize), usize>,
    /// What is to be found by name in all its fields: fonts, above all.
    pub resources: Obj,
    /// The file asks that the looks of its fields are made anew.
    pub stale: bool,
}

/// What a button on a page does.
#[derive(Debug, PartialEq)]
pub enum Press {
    /// Give these fields back what they were.
    Reset(Vec<usize>),
    Go(Target),
    /// Something the viewer itself has a name for: `NextPage` and its like.
    Viewer(String),
    /// It would send the form to an address, which is not done.
    Send,
    Nothing,
}

/// An annotation or field and those it lies within, the nearest first, each with the object it is.
struct Chain(Vec<(Option<Id>, Rc<Dict>)>);

impl Chain {
    fn new(doc: &Doc, id: Option<Id>, dict: Rc<Dict>) -> Chain {
        let mut all = vec![(id, dict)];
        let mut seen: Vec<u32> = id.iter().map(|i| i.0).collect();
        while all.len() < DEEPEST {
            let Some(&Obj::Ref(n, g)) = all[all.len() - 1].1.get("Parent") else { break };
            let Obj::Dict(up) = doc.file.get(n) else { break };
            if seen.contains(&n) {
                break;
            }
            seen.push(n);
            all.push((Some((n, g)), up));
        }
        Chain(all)
    }

    /// What it has under a key, or is left by what it lies within.
    fn at(&self, doc: &Doc, key: &str) -> Obj {
        self.0.iter().map(|d| doc.file.at(&d.1, key)).find(|o| !o.is_null()).unwrap_or(Obj::Null)
    }

    fn name(&self, doc: &Doc) -> String {
        let parts: Vec<String> = self.0.iter().rev().filter_map(|d| doc.file.at(&d.1, "T").bytes().map(text)).collect();
        parts.join(".")
    }
}

/// Text as a field holds it: a string, a stream, or a name.
fn said(doc: &Doc, o: &Obj) -> Option<String> {
    let t = match o {
        Obj::Str(s) => text(s),
        Obj::Stream(s) => text(&doc.file.stream_bytes(s)),
        Obj::Name(n) => n.to_string(),
        _ => return None,
    };
    Some(t.replace("\r\n", "\n").replace('\r', "\n").chars().take(LONGEST).collect())
}

/// The form of a document. Its fields are gathered from where they are shown, so that one that is
/// missing from the form's own list works too; those of one name are one field.
pub fn read(doc: &Doc) -> Form {
    let mut form = Form::default();
    let root = doc.file.root();
    let Some(Obj::Dict(acro)) = root.dict().map(|r| doc.file.at(r, "AcroForm")) else { return form };
    form.resources = doc.file.at(&acro, "DR");
    form.stale = doc.file.at(&acro, "NeedAppearances").bool() == Some(true);
    let (da, align) = (doc.file.at(&acro, "DA"), doc.file.at(&acro, "Q"));
    let mut known: HashMap<String, usize> = HashMap::default();
    let mut left = MOST_OPTIONS;
    // What the file says of each place: read once all the places of a field are known.
    let mut says: Vec<(Obj, Obj, Obj)> = Vec::new();
    'pages: for (page, info) in doc.pages.iter().enumerate() {
        let annots = doc.file.at(&info.dict, "Annots");
        for (index, a) in annots.array().unwrap_or(&[]).iter().enumerate().take(super::looks::MOST) {
            let id = if let Obj::Ref(n, g) = a { Some((*n, *g)) } else { None };
            let Obj::Dict(dict) = doc.file.resolve(a) else { continue };
            if doc.file.at(&dict, "Subtype").name() != Some("Widget") {
                continue;
            }
            if form.widgets.len() >= MOST_WIDGETS {
                break 'pages;
            }
            let Some(rect) = rect(&doc.file.at(&dict, "Rect")) else { continue };
            let chain = Chain::new(doc, id, dict.clone());
            let flags = chain.at(doc, "Ff").int().unwrap_or(0);
            let bit = |b: u32| flags >> (b - 1) & 1 != 0;
            let kind = match chain.at(doc, "FT").name() {
                Some("Tx") => Kind::Text,
                Some("Btn") if bit(17) => Kind::Push,
                Some("Btn") if bit(16) => Kind::Radio,
                Some("Btn") => Kind::Check,
                Some("Ch") if bit(18) => Kind::Combo,
                Some("Ch") => Kind::List,
                Some("Sig") => Kind::Signature,
                _ => continue,
            };
            let name = chain.name(doc);
            // One without a name is itself only.
            let key = if name.is_empty() { format!("\0{}", form.widgets.len()) } else { format!("{name}\0{kind:?}") };
            let field = *known.entry(key).or_insert_with(|| {
                let mut options = Vec::new();
                if matches!(kind, Kind::Combo | Kind::List) {
                    for o in chain.at(doc, "Opt").array().unwrap_or(&[]).iter().take(left) {
                        let o = doc.file.resolve(o);
                        let pair = match o.array() {
                            Some([a, b, ..]) => said(doc, &doc.file.resolve(a)).zip(said(doc, &doc.file.resolve(b))),
                            _ => said(doc, &o).map(|t| (t.clone(), t)),
                        };
                        options.extend(pair);
                    }
                    left -= options.len().min(left);
                }
                let max = chain.at(doc, "MaxLen").int().and_then(|m| usize::try_from(m).ok()).filter(|m| *m <= LONGEST);
                form.fields.push(Field {
                    tip: said(doc, &chain.at(doc, "TU")).unwrap_or_default(),
                    name,
                    kind,
                    flags,
                    max,
                    options,
                    widgets: Vec::new(),
                    holders: Vec::new(),
                    given: Value::Text(String::new()),
                    first: Value::Text(String::new()),
                });
                says.push((chain.at(doc, "V"), chain.at(doc, "DV"), chain.at(doc, "I")));
                form.fields.len() - 1
            });
            // The value is kept by the nearest that has a name.
            let holder = chain.0.iter().find(|d| d.1.has("T")).or(chain.0.first()).and_then(|d| d.0);
            let w = form.widgets.len();
            let f = &mut form.fields[field];
            f.holders.extend(holder.filter(|h| !f.holders.contains(h)));
            f.widgets.push(w);
            let own = |key: &str, or: &Obj| Some(chain.at(doc, key)).filter(|o| !o.is_null()).unwrap_or_else(|| or.clone());
            let on = state(doc, &dict).unwrap_or_else(|| if kind == Kind::Radio { format!("{}", f.widgets.len() - 1) } else { "Yes".into() });
            form.widgets.push(Widget {
                id,
                page,
                index,
                field,
                rect,
                on,
                flags: doc.file.at(&dict, "F").int().unwrap_or(0),
                da: own("DA", &da).bytes().map(|b| Rc::new(b.to_vec())).unwrap_or_default(),
                align: own("Q", &align).int().unwrap_or(0),
                dict,
            });
            form.places.insert((page, index), w);
        }
    }
    for (i, (v, dv, at)) in says.iter().enumerate() {
        let f = &form.fields[i];
        let given = match f.kind {
            Kind::Check | Kind::Radio => {
                let states: Vec<Obj> = f.widgets.iter().map(|&w| doc.file.at(&form.widgets[w].dict, "AS")).collect();
                let named = |want: &str| f.widgets.iter().map(|&w| form.widgets[w].on == want).collect::<Vec<bool>>();
                // What is shown counts, unless nothing that is shown agrees with the value.
                let shown: Vec<bool> = f.widgets.iter().zip(&states).map(|(&w, s)| s.name() == Some(&form.widgets[w].on)).collect();
                match v.name() {
                    Some(v) if v != "Off" && !shown.iter().zip(named(v)).any(|(s, n)| *s && n) => Value::On(named(v)),
                    _ => Value::On(shown),
                }
            }
            _ => value_of(doc, f, v, Some(at)),
        };
        let first = match f.kind {
            Kind::Check | Kind::Radio => Value::On(f.widgets.iter().map(|&w| dv.name().is_some_and(|d| d != "Off" && d == form.widgets[w].on)).collect()),
            _ => value_of(doc, f, dv, None),
        };
        (form.fields[i].given, form.fields[i].first) = (given, first);
    }
    form
}

/// The value of a field of text or choices, as the file writes it.
fn value_of(doc: &Doc, f: &Field, v: &Obj, at: Option<&Obj>) -> Value {
    if f.kind != Kind::List {
        // A combo box may hold its one value in a list.
        let one = v.array().and_then(|a| a.first()).map(|o| doc.file.resolve(o));
        return Value::Text(said(doc, one.as_ref().unwrap_or(v)).unwrap_or_default());
    }
    let all: Vec<String> = match v.array() {
        Some(a) => a.iter().take(f.options.len()).filter_map(|o| said(doc, &doc.file.resolve(o))).collect(),
        None => said(doc, v).into_iter().collect(),
    };
    let all: HashSet<&str> = all.iter().map(|s| s.as_str()).collect();
    let mut picked: Vec<usize> = (0..f.options.len()).filter(|&i| all.contains(&*f.options[i].0)).collect();
    // Where options share a name, the list of their places says which.
    let places: Vec<usize> = at.and_then(|a| a.array()).unwrap_or(&[]).iter().filter_map(|o| usize::try_from(o.int()?).ok()).collect();
    if picked.len() > all.len() && !places.is_empty() {
        picked.retain(|i| places.contains(i));
    }
    if !f.many() {
        picked.truncate(1);
    }
    Value::Picked(picked)
}

/// What a box to tick is called when it is on: the look it has besides the one for off.
fn state(doc: &Doc, widget: &Dict) -> Option<String> {
    let looks = doc.file.at(widget, "AP");
    ["N", "D"].iter().find_map(|k| match doc.file.at(looks.dict()?, k) {
        Obj::Dict(states) => states.0.iter().map(|s| s.0.to_string()).find(|s| s != "Off"),
        _ => None,
    })
}

impl Form {
    /// The place that an annotation of a page is, if it is one of a field.
    pub fn place(&self, page: usize, index: usize) -> Option<usize> {
        self.places.get(&(page, index)).copied()
    }

    /// The places of a page in the order the Tab key goes through them (12.5.2, `Tabs`).
    pub fn order(&self, doc: &Doc, page: usize) -> Vec<usize> {
        // They were gathered page by page.
        let from = self.widgets.partition_point(|w| w.page < page);
        let mut all: Vec<usize> = (from..self.widgets.len()).take_while(|&w| self.widgets[w].page == page).collect();
        let info = &doc.pages[page];
        let to = info.matrix(1.0);
        let corner = |w: usize| {
            let r = self.widgets[w].rect;
            let (p, q) = (to.apply((r[0], r[1])), to.apply((r[2], r[3])));
            (p.0.min(q.0), p.1.min(q.1), p.1.max(q.1))
        };
        match doc.file.at(&info.dict, "Tabs").name() {
            // Row by row: what begins above the middle of the first of a row is in the row.
            Some("R") => {
                all.sort_by(|&a, &b| corner(a).1.total_cmp(&corner(b).1));
                let (mut out, mut row): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
                let mut middle = f32::MIN;
                for w in all {
                    let c = corner(w);
                    if c.1 > middle {
                        row.sort_by(|&a, &b| corner(a).0.total_cmp(&corner(b).0));
                        out.append(&mut row);
                        middle = (c.1 + c.2) / 2.0;
                    }
                    row.push(w);
                }
                row.sort_by(|&a, &b| corner(a).0.total_cmp(&corner(b).0));
                out.append(&mut row);
                out
            }
            Some("C") => {
                all.sort_by(|&a, &b| corner(a).0.total_cmp(&corner(b).0).then(corner(a).1.total_cmp(&corner(b).1)));
                all
            }
            _ => all,
        }
    }

    /// The fields an action names, or all but those (12.7.5.3).
    fn named(&self, doc: &Doc, action: &Dict) -> Vec<usize> {
        let list = doc.file.at(action, "Fields");
        let list = list.array().unwrap_or(&[]);
        let names: Vec<String> = list
            .iter()
            .take(MOST_WIDGETS)
            .filter_map(|o| match (o, doc.file.resolve(o)) {
                (Obj::Ref(n, g), Obj::Dict(d)) => Some(Chain::new(doc, Some((*n, *g)), d).name(doc)),
                (_, other) => said(doc, &other),
            })
            .filter(|n| !n.is_empty())
            .collect();
        let exact: HashSet<&str> = names.iter().map(|n| n.as_str()).collect();
        // A name stands for all the fields under it too.
        let under = |name: &str| exact.contains(name) || name.match_indices('.').any(|(i, _)| exact.contains(&name[..i]));
        let but = doc.file.at(action, "Flags").int().unwrap_or(0) & 1 != 0;
        (0..self.fields.len()).filter(|&f| names.is_empty() && !but || under(&self.fields[f].name) != but).collect()
    }
}

impl Doc {
    /// Is it a form of the other kind only (XFA), whose pages are made by a program that knows
    /// those? What is in the file as pages then is empty, or says to wait or to get that program.
    pub fn foreign(&self) -> bool {
        let file = &self.file;
        let root = file.root();
        let Some(root) = root.dict() else { return false };
        let acro = file.at(root, "AcroForm");
        let Some(acro) = acro.dict() else { return false };
        let parts: Vec<Obj> = match file.at(acro, "XFA") {
            one @ Obj::Stream(_) => vec![one],
            // Names and pieces by turns.
            Obj::Array(a) => a.iter().skip(1).step_by(2).take(32).map(|o| file.resolve(o)).collect(),
            _ => return false,
        };
        // With fields of the kind known here it can be used, whatever else is in it.
        if !self.form().widgets.is_empty() {
            return false;
        }
        // 7.7.2: the file says that its pages are still to be made; or the form says it in its settings.
        if file.at(root, "NeedsRendering").bool() == Some(true) {
            return true;
        }
        const LONGEST: usize = 4 << 20;
        let dynamic = |o: &Obj| {
            let Some(s) = o.stream() else { return false };
            let data = file.stream_parts(s, LONGEST).data;
            let key = b"dynamicRender";
            super::file::find(&data, key).and_then(|at| data.get(at + key.len()..)).is_some_and(|rest| {
                let rest = rest.strip_prefix(b">").unwrap_or(&[]);
                rest.trim_ascii_start().starts_with(b"required")
            })
        };
        if parts.iter().any(dynamic) {
            return true;
        }
        // Or there is nothing at all to be seen or filled in.
        let empty = |o: Obj| match o {
            Obj::Stream(s) => file.stream_parts(&s, 1 << 16).data.trim_ascii().is_empty(),
            Obj::Array(a) => a.iter().all(|o| file.resolve(o).stream().is_none_or(|s| file.stream_parts(s, 1 << 16).data.trim_ascii().is_empty())),
            _ => true,
        };
        self.pages.iter().take(50).all(|p| file.at(&p.dict, "Annots").array().is_none_or(|a| a.is_empty()) && empty(file.at(&p.dict, "Contents")))
    }

    pub fn form(&self) -> &Form {
        self.form.get_or_init(|| read(self))
    }

    /// What a field holds now.
    pub fn value(&self, field: usize) -> Value {
        self.filled.borrow().get(&field).cloned().unwrap_or_else(|| self.form().fields[field].given.clone())
    }

    /// Has a field been given something other than what the file says?
    pub fn changed(&self, field: usize) -> bool {
        self.filled.borrow().contains_key(&field)
    }

    /// The fields that hold something else than the file says.
    pub fn edits(&self) -> Vec<(usize, Value)> {
        let mut all: Vec<_> = self.filled.borrow().iter().map(|(f, v)| (*f, v.clone())).collect();
        all.sort_by_key(|e| e.0);
        all
    }

    /// Take what was filled in a copy of the document.
    pub fn refill(&self, edits: Vec<(usize, Value)>) {
        *self.filled.borrow_mut() = edits.into_iter().filter(|e| e.0 < self.form().fields.len()).collect();
    }

    /// Give a field a value, as far as it takes it. Answers whether it holds something else now.
    fn put(&self, field: usize, value: Value) -> bool {
        if self.value(field) == value {
            return false;
        }
        let mut filled = self.filled.borrow_mut();
        if self.form().fields[field].given == value { filled.remove(&field) } else { filled.insert(field, value) };
        true
    }

    /// May this field be filled in?
    pub fn open_to(&self, field: usize) -> bool {
        self.allows(Self::FILL) && self.form().fields.get(field).is_some_and(|f| !f.fixed() && !matches!(f.kind, Kind::Push | Kind::Signature))
    }

    /// Write into a field of text, or a combo box.
    pub fn write(&self, field: usize, new: &str) -> bool {
        if !self.open_to(field) {
            return false;
        }
        let f = &self.form().fields[field];
        let clean = |c: char| if c == '\n' && f.multiline() { Some(c) } else if c.is_control() { matches!(c, '\n' | '\t').then_some(' ') } else { Some(c) };
        let new: String = new.replace("\r\n", "\n").replace('\r', "\n").chars().filter_map(clean).take(f.max.unwrap_or(LONGEST)).collect();
        match f.kind {
            Kind::Text => self.put(field, Value::Text(new)),
            Kind::Combo if f.typed() || new.is_empty() || f.options.iter().any(|o| o.0 == new) => self.put(field, Value::Text(new)),
            _ => false,
        }
    }

    /// Choose options of a list.
    pub fn pick(&self, field: usize, mut picked: Vec<usize>) -> bool {
        let f = match self.form().fields.get(field) {
            Some(f) if f.kind == Kind::List && self.open_to(field) => f,
            _ => return false,
        };
        picked.retain(|&i| i < f.options.len());
        picked.sort_unstable();
        picked.dedup();
        if !f.many() {
            picked.truncate(1);
        }
        self.put(field, Value::Picked(picked))
    }

    /// Press a box or a radio button: it goes on or off, and others of its field with it (12.7.4.2).
    pub fn tick(&self, widget: usize) -> bool {
        let form = self.form();
        let Some(w) = form.widgets.get(widget).filter(|w| self.open_to(w.field)) else { return false };
        let f = &form.fields[w.field];
        let Value::On(was) = self.value(w.field) else { return false };
        let Some(me) = f.widgets.iter().position(|&k| k == widget) else { return false };
        let on = !was[me];
        if f.kind == Kind::Radio && !on && f.stays() {
            return false;
        }
        let same = |i: usize| i == me || f.unison() && form.widgets[f.widgets[i]].on == w.on;
        self.put(w.field, Value::On((0..was.len()).map(|i| on && same(i)).collect()))
    }

    /// Give fields back what they were (12.7.5.3). Answers which hold something else now.
    pub fn reset(&self, fields: &[usize]) -> Vec<usize> {
        if !self.allows(Self::FILL) {
            return Vec::new();
        }
        let able = |f: &&usize| !matches!(self.form().fields[**f].kind, Kind::Push | Kind::Signature);
        fields.iter().filter(able).copied().filter(|&f| self.put(f, self.form().fields[f].first.clone())).collect()
    }

    /// What pressing a button of the form does.
    pub fn press(&self, widget: usize) -> Press {
        let form = self.form();
        let Some(w) = form.widgets.get(widget).filter(|w| form.fields[w.field].kind == Kind::Push) else { return Press::Nothing };
        let action = self.file.at(&w.dict, "A");
        let Some(a) = action.dict() else { return Press::Nothing };
        match self.file.at(a, "S").name() {
            Some("ResetForm") => Press::Reset(form.named(self, a)),
            Some("SubmitForm") => Press::Send,
            Some("Named") => match self.file.at(a, "N").name() {
                Some(n @ ("NextPage" | "PrevPage" | "FirstPage" | "LastPage" | "Print")) => Press::Viewer(n.into()),
                _ => Press::Nothing,
            },
            _ => self.action(&w.dict).map_or(Press::Nothing, Press::Go),
        }
    }
}
