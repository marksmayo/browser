//! Writing PDF files: what was filled in, added at the end of the file as it came (PDF 32000-1,
//! 7.5.6), so that nothing of it is lost; and some of its pages as a file of their own, for a
//! printer or to keep, with everything on them drawn and nothing left to fill in.

use super::crypt::md5;
use super::doc::Doc;
use super::file::File;
use super::form::{Id, Kind, Value};
use super::looks::{self, escaped};
use super::object::{untext, Dict, Obj, Stream};
use crate::font::Fonts;
use crate::map::HashMap;
use std::rc::Rc;

/// Objects being written, one after another.
struct Writer<'a> {
    file: &'a File,
    out: Vec<u8>,
    /// Where each object is: its number, generation and place.
    at: Vec<(u32, u16, usize)>,
    next: u32,
    /// Strings and streams are enciphered as those of the file are.
    sealed: bool,
    /// Writing a file of its own: the number there of each object of the old file that is asked for, and those not written yet.
    taken: Option<(HashMap<u32, u32>, Vec<u32>)>,
}

/// The generation of a reference to an object of the file being written, not of the old one.
const NEW: u16 = u16::MAX;

fn new(n: u32) -> Obj {
    Obj::Ref(n, NEW)
}

impl<'a> Writer<'a> {
    fn number(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    /// Write an object, and the streams made here that lie in it as objects of their own.
    fn object(&mut self, id: Id, o: &Obj) {
        let mut body = Vec::new();
        let mut later = Vec::new();
        match o {
            Obj::Stream(s) => {
                let mut data = self.file.raw(s);
                if self.sealed {
                    let c = self.file.crypt.as_ref().expect("a file that is sealed has a lock");
                    data = c.seal(c.streams, &data, id.0, id.1);
                }
                self.dict(&s.dict.clone().with("Length", Obj::Int(data.len() as i64)), id, &mut body, &mut later);
                body.extend(b"\nstream\n");
                body.extend(data);
                body.extend(b"\nendstream");
            }
            other => self.value(other, id, &mut body, &mut later),
        }
        self.at.push((id.0, id.1, self.out.len()));
        self.out.extend(format!("{} {} obj\n", id.0, id.1).bytes());
        self.out.extend(body);
        self.out.extend(b"\nendobj\n");
        for (n, o) in later {
            self.object((n, 0), &o);
        }
    }

    fn dict(&mut self, d: &Dict, id: Id, out: &mut Vec<u8>, later: &mut Vec<(u32, Obj)>) {
        out.extend(b"<<");
        for (k, v) in &d.0 {
            out.extend(format!("/{} ", escaped(k)).bytes());
            self.value(v, id, out, later);
            out.push(b' ');
        }
        out.extend(b">>");
    }

    fn value(&mut self, o: &Obj, id: Id, out: &mut Vec<u8>, later: &mut Vec<(u32, Obj)>) {
        match o {
            Obj::Null => out.extend(b"null"),
            Obj::Bool(b) => out.extend(b.to_string().bytes()),
            Obj::Int(i) => out.extend(i.to_string().bytes()),
            Obj::Real(r) => {
                let s = format!("{:.5}", if r.is_finite() { *r } else { 0.0 });
                out.extend(s.trim_end_matches('0').trim_end_matches('.').bytes());
            }
            Obj::Str(s) => {
                let s = match self.file.crypt.as_ref().filter(|_| self.sealed) {
                    Some(c) => c.seal(c.strings, s, id.0, id.1),
                    None => s.to_vec(),
                };
                if s.iter().all(|b| (b' '..=b'~').contains(b)) {
                    out.push(b'(');
                    for b in s {
                        if matches!(b, b'(' | b')' | b'\\') {
                            out.push(b'\\');
                        }
                        out.push(b);
                    }
                    out.push(b')');
                } else {
                    out.push(b'<');
                    s.iter().for_each(|b| out.extend(format!("{b:02X}").bytes()));
                    out.push(b'>');
                }
            }
            Obj::Name(n) => out.extend(format!("/{}", escaped(n)).bytes()),
            Obj::Array(a) => {
                out.push(b'[');
                for o in a.iter() {
                    self.value(o, id, out, later);
                    out.push(b' ');
                }
                out.push(b']');
            }
            Obj::Dict(d) => self.dict(d, id, out, later),
            // A stream is always an object of its own.
            Obj::Stream(_) => {
                let n = self.number();
                later.push((n, o.clone()));
                out.extend(format!("{n} 0 R").bytes());
            }
            Obj::Ref(n, NEW) if self.taken.is_some() => out.extend(format!("{n} 0 R").bytes()),
            Obj::Ref(n, g) => match &mut self.taken {
                None => out.extend(format!("{n} {g} R").bytes()),
                Some((known, todo)) => {
                    let to = *known.entry(*n).or_insert_with(|| {
                        todo.push(*n);
                        self.next += 1;
                        self.next - 1
                    });
                    out.extend(if to == 0 { "null".to_string() } else { format!("{to} 0 R") }.bytes());
                }
            },
        }
    }

    /// The table of the objects written, and the end of the file. `streamed`: as a stream, which
    /// may also hold `more` places.
    fn finish(mut self, mut trailer: Dict, streamed: bool, more: Vec<(u32, [usize; 3])>) -> Vec<u8> {
        self.at.sort_unstable();
        let at = self.out.len();
        let size = |next: u32| Obj::Int(next as i64);
        if !streamed {
            trailer.set("Size", size(self.next));
            let mut table = String::from("xref\n");
            // A file of its own starts with the number that is no object.
            if self.taken.is_some() {
                table += "0 1\n0000000000 65535 f \n";
            }
            for run in self.at.chunk_by(|a, b| a.0 + 1 == b.0) {
                table += &format!("{} {}\n", run[0].0, run.len());
                run.iter().for_each(|e| table += &format!("{:010} {:05} n \n", e.2, e.1));
            }
            self.out.extend(table.bytes());
            self.out.extend(b"trailer\n");
            self.plain(&trailer);
        } else {
            let own = self.number();
            trailer.set("Size", size(self.next));
            trailer.set("Type", Obj::of("XRef"));
            let mut rows: Vec<(u32, [usize; 3])> = self.at.iter().map(|e| (e.0, [1, e.2, e.1 as usize])).collect();
            rows.push((own, [1, at, 0]));
            if !more.is_empty() {
                rows.push((0, [0, 0, 65535]));
            }
            let written: crate::map::HashSet<u32> = rows.iter().map(|r| r.0).collect();
            rows.extend(more.into_iter().filter(|m| !written.contains(&m.0)));
            rows.sort_unstable();
            let (mut data, mut index) = (Vec::new(), Vec::new());
            for run in rows.chunk_by(|a, b| a.0 + 1 == b.0) {
                index.extend([Obj::Int(run[0].0 as i64), Obj::Int(run.len() as i64)]);
                for (_, [kind, a, b]) in run {
                    data.push(*kind as u8);
                    data.extend((*a as u32).to_be_bytes());
                    data.extend((*b as u16).to_be_bytes());
                }
            }
            trailer.set("W", Obj::list(vec![Obj::Int(1), Obj::Int(4), Obj::Int(2)]));
            trailer.set("Index", Obj::list(index));
            trailer.set("Length", Obj::Int(data.len() as i64));
            self.out.extend(format!("{own} 0 obj\n").bytes());
            self.plain(&trailer);
            self.out.extend(b"\nstream\n");
            self.out.extend(data);
            self.out.extend(b"\nendstream\nendobj");
        }
        self.out.extend(format!("\nstartxref\n{at}\n%%EOF\n").bytes());
        self.out
    }

    /// A trailer, which is never enciphered.
    fn plain(&mut self, d: &Dict) {
        let (sealed, mut out) = (std::mem::take(&mut self.sealed), Vec::new());
        self.dict(d, (0, 0), &mut out, &mut Vec::new());
        self.sealed = sealed;
        self.out.extend(out);
    }
}

fn bytes(b: Vec<u8>) -> Obj {
    Obj::Str(Rc::new(b))
}

/// The file with what was filled in added at its end: the values, and what the fields now look
/// like. As it came, where nothing was.
pub fn filled(doc: &Doc, fonts: &mut Fonts) -> Result<Vec<u8>, String> {
    let (file, form, edits) = (&doc.file, doc.form(), doc.edits());
    if edits.is_empty() {
        return Ok(file.data.to_vec());
    }
    // Places in the file are written in four bytes.
    if file.data.len() > 1 << 31 {
        return Err("The file is too large to be written".into());
    }
    let mut w = Writer { file, out: file.data.to_vec(), at: Vec::new(), next: file.next_number(), sealed: file.crypt.is_some(), taken: None };
    if !matches!(w.out.last(), Some(b'\n' | b'\r')) {
        w.out.push(b'\n');
    }
    // The dictionaries that change, each as the file has it until then.
    let mut changed: Vec<(Id, Dict)> = Vec::new();
    let mut place: HashMap<u32, usize> = HashMap::default();
    let mut change = |id: Id, changed: &mut Vec<(Id, Dict)>| {
        *place.entry(id.0).or_insert_with(|| {
            changed.push((id, file.get(id.0).dict().cloned().unwrap_or_default()));
            changed.len() - 1
        })
    };
    // Fields written into the list of their page have no number: they are given one.
    let mut inline: HashMap<usize, Id> = HashMap::default();
    for (f, value) in &edits {
        let field = &form.fields[*f];
        for &k in &field.widgets {
            let widget = &form.widgets[k];
            let id = widget.id.unwrap_or_else(|| {
                let id = (w.number(), 0);
                inline.insert(k, id);
                id
            });
            let at = if widget.id.is_some() {
                change(id, &mut changed)
            } else {
                changed.push((id, (*widget.dict).clone()));
                changed.len() - 1
            };
            let d = &mut changed[at].1;
            if matches!(field.kind, Kind::Check | Kind::Radio) {
                let on = looks::is_on(doc, widget, field);
                d.set("AS", Obj::of(if on { &widget.on } else { "Off" }));
                if let Some([shown, other]) = looks::marks(doc, widget, field) {
                    let states = Dict::default().with(&widget.on, Obj::Stream(shown)).with("Off", Obj::Stream(other));
                    d.set("AP", Dict::default().with("N", states.into()).into());
                }
            } else if let Some(look) = looks::widget(doc, k, Some(fonts)) {
                d.set("AP", Dict::default().with("N", Obj::Stream(look)).into());
            }
            if widget.id.is_none() && field.holders.is_empty() {
                set_value(&mut changed[at].1, field, value, form);
            }
        }
        for &h in &field.holders {
            let at = change(h, &mut changed);
            set_value(&mut changed[at].1, field, value, form);
        }
    }
    for page in 0..doc.pages.len() {
        let mine: Vec<(usize, Id)> = inline.iter().filter(|i| form.widgets[*i.0].page == page).map(|i| (form.widgets[*i.0].index, *i.1)).collect();
        if let (false, Some(n)) = (mine.is_empty(), doc.page_object(page)) {
            let mut list = file.at(&doc.pages[page].dict, "Annots").array().unwrap_or(&[]).to_vec();
            mine.iter().for_each(|(i, id)| list[*i] = Obj::Ref(id.0, id.1));
            let at = change((n, 0), &mut changed);
            changed[at].1.set("Annots", Obj::list(list));
        }
    }
    // The same form in another shape (XFA) would still hold the old values, and some readers prefer it.
    let root = file.trailer.get("Root").cloned().unwrap_or(Obj::Null);
    if let (Obj::Ref(r, g), Some(top)) = (&root, file.resolve(&root).dict()) {
        if let Some(mut acro) = file.at(top, "AcroForm").dict().filter(|a| a.has("XFA")).cloned() {
            acro.remove("XFA");
            match top.get("AcroForm") {
                Some(Obj::Ref(n, g)) => {
                    let at = change((*n, *g), &mut changed);
                    changed[at].1.remove("XFA");
                }
                _ => {
                    let at = change((*r, *g), &mut changed);
                    changed[at].1.set("AcroForm", acro.into());
                }
            }
        }
    }
    for (id, d) in changed {
        w.object(id, &d.into());
    }
    let mut trailer = Dict::default();
    for key in ["Root", "Info", "Encrypt", "ID"] {
        if let Some(v) = file.trailer.get(key) {
            trailer.set(key, v.clone());
        }
    }
    // The first half says which file it is, and is part of its lock; the second, which state of it.
    if let Some(id) = file.at(&trailer, "ID").array().and_then(|a| a.first()).map(|o| file.resolve(o)).filter(|o| o.bytes().is_some()) {
        trailer.set("ID", Obj::list(vec![id, bytes(md5(&w.out).to_vec())]));
    }
    Ok(match file.newest() {
        Some((at, streamed)) => w.finish(trailer.with("Prev", Obj::Int(at as i64)), streamed, Vec::new()),
        // Its tables are wrong, and one is written that says where everything is.
        None => w.finish(trailer, true, file.places()),
    })
}

/// Put a value into the dictionary that holds it.
fn set_value(d: &mut Dict, field: &super::form::Field, value: &Value, form: &super::form::Form) {
    // The value again with its formatting, and which options are chosen: as they were before.
    d.remove("RV");
    d.remove("I");
    let v = match value {
        Value::Text(t) => bytes(untext(t)),
        Value::On(on) => Obj::of(on.iter().position(|o| *o).map_or("Off", |i| &form.widgets[field.widgets[i]].on)),
        Value::Picked(p) => {
            if !p.is_empty() {
                d.set("I", Obj::list(p.iter().map(|i| Obj::Int(*i as i64)).collect()));
            }
            let all: Vec<Obj> = p.iter().map(|&i| bytes(untext(&field.options[i].0))).collect();
            if all.len() == 1 { all[0].clone() } else { Obj::list(all) }
        }
    };
    d.set("V", v);
}

/// Some pages of a document as a file of their own. Notes and fields are drawn as part of the
/// pages, and of the rest of the document only what those pages need goes with them.
pub fn pages(doc: &Doc, which: &[usize], fonts: &mut Fonts) -> Result<Vec<u8>, String> {
    let file = &doc.file;
    let mut known: HashMap<u32, u32> = HashMap::default();
    // Nothing leads back to the tree of pages, or to pages that are not taken: references to those are nothing.
    for n in doc.page_objects() {
        known.insert(n, 0);
    }
    let mut w = Writer { file, out: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(), at: Vec::new(), next: 4, sealed: false, taken: Some((known, Vec::new())) };
    let mut kids = Vec::new();
    for &p in which {
        let Some(info) = doc.pages.get(p) else { continue };
        let mut d = Dict::default().with("Type", Obj::of("Page")).with("MediaBox", Obj::numbers(&info.area)).with("Rotate", Obj::Int(info.turns as i64 * 90)).with("UserUnit", Obj::Real(info.unit as f64));
        if let Some(g) = info.dict.get("Group") {
            d.set("Group", g.clone());
        }
        let content = match info.dict.get("Contents") {
            Some(o) => match file.resolve(o) {
                Obj::Array(a) => a.to_vec(),
                Obj::Stream(_) => vec![o.clone()],
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        let mut resources = info.resources.dict().cloned().unwrap_or_default();
        let mut pictures = file.at(&resources, "XObject").dict().cloned().unwrap_or_default();
        let mut over = String::from("\nQ\n");
        for (i, (look, m)) in looks::shown(doc, p, looks::For::Paper, Some(fonts)).into_iter().enumerate() {
            let name = format!("SwLook{i}");
            over += &format!("q {} {} {} {} {} {} cm /{name} Do Q\n", m.a, m.b, m.c, m.d, m.e, m.f);
            let form = Stream { dict: look.dict.clone().with("Type", Obj::of("XObject")).with("Subtype", Obj::of("Form")), at: look.at, len: look.len, id: look.id, own: look.own.clone() };
            pictures.set(&name, Obj::Stream(Rc::new(form)));
        }
        if !pictures.0.is_empty() {
            resources.set("XObject", pictures.into());
        }
        d.set("Resources", resources.into());
        let (before, after) = (w.number(), w.number());
        let all: Vec<Obj> = std::iter::once(new(before)).chain(content).chain([new(after)]).collect();
        d.set("Contents", Obj::list(all));
        d.set("Parent", new(2));
        let n = w.number();
        w.object((n, 0), &d.into());
        w.object((before, 0), &Stream::made(Dict::default(), b"q\n".to_vec()));
        w.object((after, 0), &Stream::made(Dict::default(), over.into_bytes()));
        kids.push(new(n));
    }
    if kids.is_empty() {
        return Err("There are no pages to write".into());
    }
    let count = kids.len() as i64;
    w.object((2, 0), &Dict::default().with("Type", Obj::of("Pages")).with("Count", Obj::Int(count)).with("Kids", Obj::list(kids)).into());
    let mut root = Dict::default().with("Type", Obj::of("Catalog")).with("Pages", new(2));
    // Which layers are hidden.
    if let Some(o) = file.root().dict().and_then(|r| r.get("OCProperties")) {
        root.set("OCProperties", o.clone());
    }
    w.object((1, 0), &root.into());
    w.object((3, 0), &Dict::default().with("Title", bytes(untext(doc.title.as_deref().unwrap_or("")))).with("Producer", bytes(b"Swish".to_vec())).into());
    while let Some(n) = w.taken.as_mut().and_then(|t| t.1.pop()) {
        let to = w.taken.as_ref().expect("a file of its own").0[&n];
        if w.out.len() > 1 << 31 {
            return Err("The file is too large to be written".into());
        }
        w.object((to, 0), &file.get(n));
    }
    Ok(w.finish(Dict::default().with("Root", new(1)).with("Info", new(3)), false, Vec::new()))
}
