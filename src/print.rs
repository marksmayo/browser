//! Printing: what there is to print with, how a page goes on a sheet, and getting pages to a
//! printer or into a PDF file. What is printed is anything that has pages and can draw them: a
//! PDF today. A web page is to be another, once it can be laid out for paper.
//!
//! The panel that asks how (`print/panel.js`) is part of the browser's own page that shows what is
//! printed, and speaks to this by way of `ask`. All that takes time is done on threads of its own.

use crate::layout::Image;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use url::Url;

#[cfg(any(unix, test))]
mod cups;
#[cfg(windows)]
pub mod windows;

/// The panel, a script that gives its page a function `printPanel`.
pub const PANEL: &str = include_str!("print/panel.js");
/// The printer that is none: what is printed is kept as a PDF file.
const FILE: &str = "pdf:";
/// The most copies, and the most sheets one job makes.
const MOST_COPIES: u32 = 999;
const MOST_SHEETS: usize = 100_000;
/// The most pixels one page is drawn on for a printer.
const MOST_PIXELS: f32 = 36e6;

/// Something with pages that can draw themselves.
pub trait Pages {
    fn count(&self) -> usize;
    /// How wide and high a page is, in points.
    fn size(&self, page: usize) -> (f32, f32);
    /// A page as a picture so many pixels wide and high.
    fn draw(&mut self, page: usize, w: usize, h: usize) -> Option<Image>;
    /// Some of the pages as a PDF file.
    fn pdf(&mut self, pages: &[usize]) -> Result<Vec<u8>, String>;
}

/// Makes the pages on the thread that prints them.
pub type Make = Box<dyn FnOnce() -> Result<Box<dyn Pages>, String> + Send>;

/// How large a page is on its sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// As large as the part of the sheet that the printer reaches.
    Area,
    /// As large as the sheet.
    Paper,
    /// So many times its own size.
    Scale(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    /// As each page is: wide ones on a sheet turned on its side.
    Auto,
    Upright,
    Sideways,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sides {
    One,
    /// On both, turned over like a book, or like a notepad.
    Long,
    Short,
}

/// What is to be printed, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub title: String,
    pub printer: String,
    /// Counted from nought.
    pub pages: Vec<usize>,
    pub copies: u32,
    /// The copies come one after another, not all of a page together.
    pub collate: bool,
    pub fit: Fit,
    pub turn: Turn,
    pub colour: bool,
    pub sides: Sides,
    /// What the printer calls the paper; empty for the one it has in.
    pub paper: String,
}

/// A printer, by the name the system has for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Printer {
    pub name: String,
    pub default: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paper {
    pub id: String,
    pub name: String,
    /// In points.
    pub size: (f32, f32),
}

/// What a printer can do.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub colour: bool,
    pub both: bool,
    pub papers: Vec<Paper>,
    /// The paper it has in, and how much of it at each edge the printer does not reach: left, top, right, bottom.
    pub paper: String,
    pub size: (f32, f32),
    pub edges: [f32; 4],
}

/// How far a job is, and whether it is to stop.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub of: AtomicUsize,
    pub stop: AtomicBool,
}

impl Progress {
    /// Another sheet begins; an error if the job was stopped.
    pub fn step(&self) -> Result<(), String> {
        self.done.fetch_add(1, Ordering::Relaxed);
        if self.stop.load(Ordering::Relaxed) { Err(STOPPED.into()) } else { Ok(()) }
    }
}

pub const STOPPED: &str = "Printing was stopped";

/// The system's printers.
pub trait Spooler: Send + Sync {
    fn printers(&self) -> Result<Vec<Printer>, String>;
    fn about(&self, printer: &str) -> Result<About, String>;
    fn print(&self, job: &Job, pages: &mut dyn Pages, progress: &Progress) -> Result<(), String>;
}

/// No test gets at a printer there is: they have one that only writes down what it is given.
fn system() -> &'static dyn Spooler {
    #[cfg(test)]
    return &tests::Fake;
    #[cfg(all(windows, not(test)))]
    return &windows::Gdi;
    #[cfg(all(unix, not(test)))]
    return &cups::Cups;
    #[cfg(not(any(windows, unix, test)))]
    compile_error!("there is no way to print on this system yet");
}

// ───────────────────────────── pages and sheets ─────────────────────────────

/// The pages asked for, in order and each once: `1-5, 8, 11-`, `odd`, `even`, or all.
pub fn chosen(said: &str, count: usize) -> Result<Vec<usize>, String> {
    let said = said.trim();
    match said {
        "" => return Ok((0..count).collect()),
        "odd" => return Ok((0..count).step_by(2).collect()),
        "even" => return Ok((1..count).step_by(2).collect()),
        _ => {}
    }
    let mut out = Vec::new();
    for part in said.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let bad = || format!("\u{201C}{}\u{201D} is no range of pages: try 1-5, 8, 11-13", part.chars().take(40).collect::<String>());
        let number = |s: &str| s.trim().parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(bad);
        let (from, to) = match part.split_once(['-', '\u{2013}']) {
            Some((a, b)) if !(a.trim().is_empty() && b.trim().is_empty()) => (if a.trim().is_empty() { 1 } else { number(a)? }, if b.trim().is_empty() { count } else { number(b)? }),
            Some(_) => return Err(bad()),
            None => (number(part)?, number(part)?),
        };
        if from > count || to > count {
            return Err(format!("There is no page {}: the last is {count}", from.max(to)));
        }
        if from > to {
            return Err(bad());
        }
        out.extend(from - 1..to);
        if out.len() > MOST_SHEETS {
            out.sort_unstable();
            out.dedup();
        }
    }
    if out.is_empty() {
        return Err("Say which pages, such as 1-5, 8, 11-13".into());
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// Where a page goes on its sheet, in points from the top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The sheet lies on its side, and is so wide and high.
    pub sideways: bool,
    pub sheet: (f32, f32),
    pub at: (f32, f32),
    pub size: (f32, f32),
}

/// Put a page on a sheet of a size given upright, of which the printer does not reach the edges.
pub fn placed(page: (f32, f32), sheet: (f32, f32), edges: [f32; 4], fit: Fit, turn: Turn) -> Placed {
    let sideways = match turn {
        Turn::Auto => page.0 > page.1,
        Turn::Upright => false,
        Turn::Sideways => true,
    };
    let [l, t, r, b] = edges;
    let (sheet, [l, t, r, b]) = if sideways { ((sheet.1, sheet.0), [t, r, b, l]) } else { (sheet, [l, t, r, b]) };
    let (w, h) = (page.0.max(1.0), page.1.max(1.0));
    let (room, from) = match fit {
        Fit::Area => (((sheet.0 - l - r).max(1.0), (sheet.1 - t - b).max(1.0)), (l, t)),
        _ => (sheet, (0.0, 0.0)),
    };
    let k = match fit {
        Fit::Scale(k) => k,
        _ => (room.0 / w).min(room.1 / h),
    };
    let size = (w * k, h * k);
    Placed { sideways, sheet, at: (from.0 + (room.0 - size.0) / 2.0, from.1 + (room.1 - size.1) / 2.0), size }
}

/// The sides of sheets a job makes, one after another: a page on each, or none where a copy is to begin on a fresh sheet.
pub fn sheets(job: &Job, copies: u32) -> Vec<Option<usize>> {
    let blank = job.sides != Sides::One && job.pages.len() % 2 == 1 && copies > 1;
    let mut out = Vec::new();
    if job.collate || copies <= 1 {
        for copy in 0..copies {
            out.extend(job.pages.iter().map(|p| Some(*p)));
            if blank && copy + 1 < copies {
                out.push(None);
            }
        }
    } else {
        // The copies of a page: on both sides of their sheets, they go in pairs of pages.
        let group = if job.sides == Sides::One { 1 } else { 2 };
        for pages in job.pages.chunks(group) {
            for _ in 0..copies {
                out.extend((0..group).map(|i| pages.get(i).copied()));
            }
        }
        while out.last() == Some(&None) {
            out.pop();
        }
    }
    out
}

/// How many pixels to an inch a page is drawn at, for a printer of so many dots: fine where there
/// is only black and grey, less so in colour, where it is the shades that count and the picture is much larger.
pub fn fineness(pages: &mut dyn Pages, page: usize, size: (f32, f32), dots: f32, colour: bool) -> f32 {
    let own = pages.size(page);
    let k = (200.0 / own.0.max(own.1).max(1.0)).min(1.0);
    let small = pages.draw(page, (own.0 * k).ceil().max(1.0) as usize, (own.1 * k).ceil().max(1.0) as usize);
    let shades = colour && small.is_some_and(|i| i.rgba.chunks_exact(4).any(|p| !grey(p)));
    let most = (MOST_PIXELS / (size.0 * size.1).max(1.0)).sqrt() * 72.0;
    dots.min(if shades { 300.0 } else { 600.0 }).min(most).max(1.0)
}

fn grey(p: &[u8]) -> bool {
    p[0].abs_diff(p[1]) < 4 && p[1].abs_diff(p[2]) < 4
}

/// A part of a picture that is not all white, and whether it is all grey.
#[derive(Debug, PartialEq)]
pub struct Band {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub grey: bool,
}

/// The bands of a picture that have to be sent: most of most pages is white.
pub fn bands(img: &Image) -> Vec<Band> {
    const HIGH: usize = 64;
    let (w, h) = (img.w as usize, img.h as usize);
    let mut out = Vec::new();
    for y in (0..h).step_by(HIGH) {
        let high = HIGH.min(h - y);
        let (mut x0, mut x1, mut plain, mut y0, mut y1) = (w, 0, true, h, 0);
        for row in y..y + high {
            let px = &img.rgba[row * w * 4..(row + 1) * w * 4];
            let inked = |p: &[u8]| p[..3] != [255, 255, 255];
            let Some(a) = px.chunks_exact(4).position(inked) else { continue };
            let b = px.chunks_exact(4).rposition(inked).unwrap_or(a);
            (x0, x1, y0, y1) = (x0.min(a), x1.max(b + 1), y0.min(row), row + 1);
            plain &= px[a * 4..(b + 1) * 4].chunks_exact(4).all(grey);
        }
        if x1 > x0 {
            out.push(Band { x: x0, y: y0, w: x1 - x0, h: y1 - y0, grey: plain });
        }
    }
    out
}

/// Take the colour out of a picture.
pub fn bleach(img: &mut Image) {
    for p in img.rgba.chunks_exact_mut(4) {
        let v = ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114 + 500) / 1000) as u8;
        p[..3].fill(v);
    }
}

// ───────────────────────────── what the panel asks ─────────────────────────────

/// What is being found out, or printed, for the page of this thread.
#[derive(Default)]
struct Desk {
    printers: Option<Receiver<Result<Vec<Printer>, String>>>,
    about: Option<(String, Receiver<Result<About, String>>)>,
    job: Option<(Arc<Progress>, Receiver<Result<Option<Vec<u8>>, String>>)>,
}

thread_local! {
    static DESK: RefCell<Desk> = RefCell::new(Desk::default());
}

/// Do something that may take long on a thread of its own.
fn aside<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    // Drawing goes as deep as what is drawn.
    let _ = std::thread::Builder::new().name("print".into()).stack_size(64 << 20).spawn(move || tx.send(f()));
    rx
}

/// What there is of an answer that is waited for: none yet, or what it is.
fn taken<T>(rx: &Receiver<Result<T, String>>) -> Option<Result<T, String>> {
    match rx.try_recv() {
        Ok(got) => Some(got),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err("Something went wrong while printing".into())),
    }
}

fn wrong(why: impl Into<String>) -> Value {
    json!({ "error": why.into() })
}

impl Job {
    /// A job as the panel tells of it.
    fn read(v: &Value, title: &str, count: usize) -> Result<Job, String> {
        let s = |k: &str| v[k].as_str().unwrap_or("");
        let job = Job {
            title: title.chars().filter(|c| !c.is_control()).take(120).collect(),
            printer: s("printer").to_string(),
            pages: chosen(s("pages"), count)?,
            copies: v["copies"].as_u64().filter(|c| (1..=MOST_COPIES as u64).contains(c)).ok_or_else(|| format!("The number of copies is from 1 to {MOST_COPIES}"))? as u32,
            collate: v["collate"].as_bool().unwrap_or(true),
            fit: fit(v)?,
            turn: turn(v),
            colour: v["colour"].as_bool().unwrap_or(true),
            sides: match s("sides") {
                "long" => Sides::Long,
                "short" => Sides::Short,
                _ => Sides::One,
            },
            paper: s("paper").to_string(),
        };
        match () {
            _ if job.printer.is_empty() => Err("There is no printer to print with".into()),
            _ if job.pages.is_empty() => Err("There are no such pages".into()),
            _ if job.pages.len().saturating_mul(job.copies as usize) > MOST_SHEETS => Err("That is more paper than is printed on at once".into()),
            _ => Ok(job),
        }
    }
}

fn fit(v: &Value) -> Result<Fit, String> {
    Ok(match v["fit"].as_str() {
        Some("paper") => Fit::Paper,
        Some("scale") => Fit::Scale(v["scale"].as_f64().filter(|s| (10.0..=400.0).contains(s)).ok_or("The scale is from 10 to 400 percent")? as f32 / 100.0),
        _ => Fit::Area,
    })
}

fn turn(v: &Value) -> Turn {
    match v["turn"].as_str() {
        Some("upright") => Turn::Upright,
        Some("sideways") => Turn::Sideways,
        _ => Turn::Auto,
    }
}

/// Something the panel asks: what printers there are (`printers`), what one can do (`about`), where a page
/// goes on its sheet (`place`), to print (`print`), how far that is (`progress`), and to stop it (`stop`).
/// `count` and `size` are of what is printed, `from` where it is from, and `make` makes it again on
/// another thread. `acted`: the user has just done something.
pub fn ask(v: &Value, title: &str, from: &Url, count: usize, size: &dyn Fn(usize) -> (f32, f32), acted: bool, make: impl FnOnce() -> Make) -> Value {
    DESK.with(|d| {
        let mut d = d.borrow_mut();
        let printer = v["printer"].as_str().unwrap_or("").to_string();
        match v["do"].as_str().unwrap_or("") {
            "printers" => {
                let rx = d.printers.get_or_insert_with(|| aside(|| system().printers()));
                let Some(got) = taken(rx) else { return json!({ "wait": true }) };
                d.printers = None;
                let (list, why) = got.map_or_else(|e| (Vec::new(), e), |l| (l, String::new()));
                let mut all: Vec<Value> = list.iter().map(|p| json!({ "id": p.name, "name": p.name, "default": p.default })).collect();
                all.push(json!({ "id": FILE, "name": "Save as PDF", "default": false }));
                json!({ "printers": all, "why": why })
            }
            "about" if printer == FILE => json!({ "file": true }),
            "about" => {
                if d.about.as_ref().is_none_or(|a| a.0 != printer) {
                    let name = printer.clone();
                    d.about = Some((printer, aside(move || system().about(&name))));
                }
                let Some(got) = d.about.as_ref().and_then(|a| taken(&a.1)) else { return json!({ "wait": true }) };
                d.about = None;
                match got {
                    Ok(a) => json!({
                        "colour": a.colour, "both": a.both, "paper": a.paper, "size": [a.size.0, a.size.1], "edges": a.edges,
                        "papers": a.papers.iter().map(|p| json!({ "id": p.id, "name": p.name, "size": [p.size.0, p.size.1] })).collect::<Vec<_>>(),
                    }),
                    Err(e) => wrong(e),
                }
            }
            "chosen" => match chosen(v["pages"].as_str().unwrap_or(""), count) {
                Ok(pages) => json!({ "pages": pages }),
                Err(e) => wrong(e),
            },
            "place" => {
                let n = |k: &str, i: usize| v[k][i].as_f64().filter(|v| (0.0..1e5).contains(v)).unwrap_or(0.0) as f32;
                let page = v["page"].as_u64().unwrap_or(0) as usize;
                if page >= count {
                    return wrong("There is no such page");
                }
                let own = size(page);
                let sheet = if printer == FILE { own } else { (n("size", 0).max(36.0), n("size", 1).max(36.0)) };
                let (fit, turn) = if printer == FILE { (Fit::Scale(1.0), Turn::Upright) } else { (fit(v).unwrap_or(Fit::Scale(1.0)), turn(v)) };
                let p = placed(own, sheet, std::array::from_fn(|i| n("edges", i)), fit, turn);
                json!({ "sheet": [p.sheet.0, p.sheet.1], "at": [p.at.0, p.at.1], "size": [p.size.0, p.size.1] })
            }
            // Nothing is printed unless the user has just asked for it.
            "print" if !acted => wrong("Press Print to print"),
            "print" if d.job.is_some() => wrong("Another job is not done yet"),
            "print" => {
                let job = match Job::read(v, title, count) {
                    Ok(job) => job,
                    Err(e) => return wrong(e),
                };
                let (make, progress) = (make(), Arc::new(Progress::default()));
                progress.of.store(job.pages.len(), Ordering::Relaxed);
                let seen = progress.clone();
                d.job = Some((progress, aside(move || {
                    let mut pages = make()?;
                    if job.printer == FILE {
                        return pages.pdf(&job.pages).map(Some);
                    }
                    system().print(&job, &mut *pages, &seen).map(|_| None)
                })));
                json!({ "ok": true })
            }
            "stop" => {
                if let Some((p, _)) = &d.job {
                    p.stop.store(true, Ordering::Relaxed);
                }
                json!({ "ok": true })
            }
            "progress" => {
                let Some((p, rx)) = &d.job else { return json!({ "end": "" }) };
                let Some(got) = taken(rx) else {
                    return json!({ "done": p.done.load(Ordering::Relaxed), "of": p.of.load(Ordering::Relaxed) });
                };
                let stopped = p.stop.load(Ordering::Relaxed);
                d.job = None;
                match got {
                    Ok(Some(_)) if stopped => json!({ "end": STOPPED }),
                    Ok(Some(file)) => {
                        let name = title.strip_suffix(".pdf").unwrap_or(title);
                        match crate::downloads::save(&format!("{name}.pdf"), &file, from) {
                            Ok(k) => json!({ "end": format!("{} is kept in Downloads (Ctrl+J)", k.name) }),
                            Err(e) => wrong(format!("Not kept: {e}")),
                        }
                    }
                    Ok(None) => json!({ "end": "Sent to the printer" }),
                    Err(e) if e == STOPPED => json!({ "end": e }),
                    Err(e) => wrong(e),
                }
            }
            _ => wrong("That is not known"),
        }
    })
}

/// The jobs given to the printer of the tests.
#[cfg(test)]
pub static PRINTED: std::sync::Mutex<Vec<(Job, Vec<(u32, u32)>)>> = std::sync::Mutex::new(Vec::new());
#[cfg(test)]
pub mod tests {
    use super::*;

    /// A printer that is none: it has each page drawn small, and writes down what it was given.
    pub struct Fake;

    impl Spooler for Fake {
        fn printers(&self) -> Result<Vec<Printer>, String> {
            Ok(vec![Printer { name: "Grey one".into(), default: false }, Printer { name: "Good one".into(), default: true }])
        }
        fn about(&self, printer: &str) -> Result<About, String> {
            let good = printer == "Good one";
            if !good && printer != "Grey one" {
                return Err("There is no such printer".into());
            }
            let paper = |id: &str, size| Paper { id: id.into(), name: id.into(), size };
            Ok(About { colour: good, both: good, papers: vec![paper("A4", (595.0, 842.0)), paper("Letter", (612.0, 792.0))], paper: "A4".into(), size: (595.0, 842.0), edges: [12.0; 4] })
        }
        fn print(&self, job: &Job, pages: &mut dyn Pages, progress: &Progress) -> Result<(), String> {
            let mut drawn = Vec::new();
            for p in sheets(job, job.copies).into_iter().flatten() {
                progress.step()?;
                let (w, h) = pages.size(p);
                let img = pages.draw(p, w as usize, h as usize).ok_or("a page could not be drawn")?;
                drawn.push((img.w, img.h));
            }
            PRINTED.lock().unwrap().push((job.clone(), drawn));
            Ok(())
        }
    }

    /// Pages of plain colours.
    pub struct Plain(pub Vec<(f32, f32, [u8; 3])>);

    impl Pages for Plain {
        fn count(&self) -> usize {
            self.0.len()
        }
        fn size(&self, page: usize) -> (f32, f32) {
            (self.0[page].0, self.0[page].1)
        }
        fn draw(&mut self, page: usize, w: usize, h: usize) -> Option<Image> {
            let c = self.0[page].2;
            // White, with a block of its colour in the middle.
            let px = (0..w * h).flat_map(|i| if (w / 4..w / 2).contains(&(i % w)) && (h / 4..h / 2).contains(&(i / w)) { [c[0], c[1], c[2], 255] } else { [255; 4] }).collect();
            Some(Image::new(w as u32, h as u32, px))
        }
        fn pdf(&mut self, pages: &[usize]) -> Result<Vec<u8>, String> {
            Ok(format!("{pages:?}").into_bytes())
        }
    }

    pub fn job() -> Job {
        Job { title: "A title".into(), printer: "Good one".into(), pages: vec![0, 1, 2], copies: 1, collate: true, fit: Fit::Area, turn: Turn::Auto, colour: true, sides: Sides::One, paper: String::new() }
    }

    #[test]
    fn pages_are_chosen_by_ranges() {
        let is = |said: &str, want: &[usize]| assert_eq!(chosen(said, 10).as_deref(), Ok(want), "{said}");
        is("", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        is("odd", &[0, 2, 4, 6, 8]);
        is("even", &[1, 3, 5, 7, 9]);
        is("1-3, 5", &[0, 1, 2, 4]);
        is(" 8 - , 2\u{2013}2,", &[1, 7, 8, 9]);
        is("-2", &[0, 1]);
        is("3,1,2-3", &[0, 1, 2]);
        for bad in ["0", "x", "1-x", "3-1", "-", "11", "9-11", ",", "1--2", "99999999999999999999999"] {
            assert!(chosen(bad, 10).is_err(), "{bad}");
        }
        // A great many of them cost no more than there are pages.
        assert_eq!(chosen(&"1-,".repeat(2000), 1000).unwrap().len(), 1000);
    }

    #[test]
    fn a_page_is_fitted_to_its_sheet() {
        let (a4, edges) = ((600.0, 800.0), [10.0, 20.0, 30.0, 40.0]);
        // As large as the printer reaches, in the middle of what it reaches.
        let p = placed((280.0, 370.0), a4, edges, Fit::Area, Turn::Auto);
        assert_eq!((p.sideways, p.sheet, p.at, p.size), (false, a4, (10.0, 20.0), (560.0, 740.0)));
        assert_eq!(placed((300.0, 200.0), a4, edges, Fit::Paper, Turn::Upright), Placed { sideways: false, sheet: a4, at: (0.0, 200.0), size: (600.0, 400.0) });
        // A wide page turns the sheet, and the edges with it.
        let p = placed((800.0, 300.0), a4, edges, Fit::Area, Turn::Auto);
        assert_eq!((p.sideways, p.sheet, p.at.0, p.size.0), (true, (800.0, 600.0), 20.0, 740.0));
        // Its own size, in the middle; larger than the sheet, it is cut on all sides alike.
        assert_eq!(placed((100.0, 100.0), a4, edges, Fit::Scale(1.0), Turn::Auto).at, (250.0, 350.0));
        assert_eq!(placed((1000.0, 1000.0), a4, edges, Fit::Scale(1.0), Turn::Auto).at, (-200.0, -100.0));
    }

    #[test]
    fn copies_follow_one_another_or_lie_together() {
        let of = |sides, collate, copies, n: usize| sheets(&Job { sides, collate, pages: (0..n).collect(), ..job() }, copies).iter().map(|p| p.map_or("-".into(), |p| p.to_string())).collect::<String>();
        assert_eq!(of(Sides::One, true, 2, 3), "012012");
        assert_eq!(of(Sides::One, false, 2, 3), "001122");
        // On both sides, a copy of an odd number of pages leaves the back of its last sheet empty.
        assert_eq!(of(Sides::Long, true, 2, 3), "012-012");
        assert_eq!(of(Sides::Long, true, 2, 2), "0101");
        assert_eq!(of(Sides::Short, false, 2, 3), "01012-2");
        assert_eq!(of(Sides::Long, true, 1, 3), "012");
    }

    #[test]
    fn only_what_has_ink_is_sent() {
        let mut pages = Plain(vec![(100.0, 200.0, [0, 0, 0]), (100.0, 200.0, [200, 10, 10])]);
        let img = pages.draw(0, 100, 200).unwrap();
        assert_eq!(bands(&img), [Band { x: 25, y: 50, w: 25, h: 14, grey: true }, Band { x: 25, y: 64, w: 25, h: 36, grey: true }]);
        let mut img = pages.draw(1, 100, 200).unwrap();
        assert!(!bands(&img)[0].grey);
        bleach(&mut img);
        assert!(bands(&img)[0].grey);
        // Black is drawn finer than colour; and nothing larger than there is room for.
        assert_eq!(fineness(&mut pages, 0, (100.0, 200.0), 1200.0, true), 600.0);
        assert_eq!(fineness(&mut pages, 1, (100.0, 200.0), 1200.0, true), 300.0);
        assert_eq!(fineness(&mut pages, 1, (100.0, 200.0), 1200.0, false), 600.0);
        assert_eq!(fineness(&mut pages, 1, (100.0, 200.0), 200.0, true), 200.0);
        assert!(fineness(&mut pages, 0, (7200.0, 7200.0), 600.0, true) < 61.0);
    }

    /// Ask until there is an answer.
    fn patient(v: Value, acted: bool) -> Value {
        let url = Url::parse("https://example.test/a.pdf").unwrap();
        for _ in 0..2000 {
            let got = ask(&v, "A title", &url, 3, &|_| (100.0, 200.0), acted, || Box::new(|| Ok(Box::new(Plain(vec![(100.0, 200.0, [0; 3]); 3])) as Box<dyn Pages>)));
            if got["wait"] != true && got["done"].is_null() {
                return got;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no answer to {v}");
    }

    #[test]
    fn the_panel_asks_and_a_job_is_printed() {
        let got = patient(json!({ "do": "printers" }), false);
        let names: Vec<&str> = got["printers"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Grey one", "Good one", "Save as PDF"]);
        assert_eq!(patient(json!({ "do": "about", "printer": "Grey one" }), false)["both"], false);
        assert!(patient(json!({ "do": "about", "printer": "None" }), false)["error"].is_string());
        let mut print = json!({ "do": "print", "printer": "Good one", "pages": "2-3", "copies": 2, "sides": "long", "fit": "scale", "scale": 50, "turn": "sideways", "colour": false, "paper": "panel test" });
        // Not by itself.
        assert!(patient(print.clone(), false)["error"].is_string());
        assert_eq!(patient(json!({ "do": "progress" }), false)["end"], "");
        assert_eq!(patient(print.clone(), true)["ok"], true);
        assert_eq!(patient(json!({ "do": "progress" }), false)["end"], "Sent to the printer");
        let all = PRINTED.lock().unwrap();
        let (job, drawn) = all.iter().find(|j| j.0.paper == "panel test").unwrap();
        assert_eq!((&job.pages[..], job.copies, job.sides, job.fit, job.turn, job.colour), (&[1, 2][..], 2, Sides::Long, Fit::Scale(0.5), Turn::Sideways, false));
        assert_eq!(drawn.len(), 4);
        drop(all);
        for (key, bad) in [("pages", json!("7")), ("copies", json!(0)), ("copies", json!(1e9)), ("scale", json!(1e9)), ("printer", json!(""))] {
            let was = print[key].take();
            print[key] = bad;
            assert!(patient(print.clone(), true)["error"].is_string(), "{key}");
            print[key] = was;
        }
    }
}
