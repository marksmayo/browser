//! Font loading, metrics and glyph rasterisation.
//!
//! Start-up cost matters: well-known families are loaded straight from their
//! usual file locations, and the (slow) system font scan only happens the
//! first time a page asks for a family we cannot find that way.

use crate::webfont::{FontRule, Source};
use ab_glyph::{Font, FontVec, GlyphId, PxScale, VariableFont};
use crate::map::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

pub struct Face {
    font: FontVec,
    upm: f32,
    pub ascent: f32,  // in em units
    pub descent: f32, // positive, in em units
    pub line_gap: f32,
    ascii_adv: [f32; 128], // in em units
    ascii_gid: [u16; 128],
    /// Drawn heavier or slanted, for a family that has no such face of its own.
    bold: bool,
    slant: bool,
}

pub struct Glyph {
    pub w: usize,
    pub h: usize,
    pub left: i32,
    pub top: i32,
    pub cov: Vec<u8>,
}

/// What a font-family list, weight and slant come down to: the faces to look in, character by
/// character. Layout and paint refer to one of these by its index.
struct Stack {
    families: Vec<String>,
    weight: u16,
    italic: bool,
    /// The faces found so far, each with the characters it is for (none: all).
    faces: Vec<(usize, Option<Rc<[(u32, u32)]>>)>,
    /// How many of the families have been looked up.
    looked: usize,
    /// The first face with a space: its metrics are the line's.
    primary: usize,
    ascii: [(u32, u16, f32); 128],
    /// Where other characters were found: face, glyph and advance in em units.
    other: HashMap<char, (u32, u16, f32)>,
}

struct WebFace {
    rule: FontRule,
    /// Where its data came from, once it is loaded.
    loaded: Option<Loaded>,
    failed: bool,
}

#[derive(Clone)]
enum Loaded {
    Data(String),
    Face(usize),
}

pub struct Fonts {
    faces: Vec<Option<Face>>,
    stacks: Vec<Stack>,
    by_stack: HashMap<(Vec<String>, u16, bool), usize>,
    by_key: HashMap<(String, bool, bool), Option<usize>>,
    by_path: HashMap<(PathBuf, u32), usize>,
    db: Option<fontdb::Database>,
    glyphs: HashMap<(u32, u16, u32), Glyph>,
    fallback: Option<usize>,
    web: Vec<WebFace>,
    /// Unpacked font files by URL; `None` for one that could not be used.
    web_data: HashMap<String, Option<Vec<u8>>>,
    /// Faces made from them, by URL, weight (of a variable font) and synthetic bold and slant.
    web_faces: HashMap<(String, u16, bool, bool), usize>,
    /// Blocks of 128 characters that no system font covers.
    barren: crate::map::HashSet<u32>,
}

/// Fonts to look in for characters the page's own fonts lack.
#[cfg(windows)]
const FALLBACK: &[(&str, u32)] = &[
    ("segoeui.ttf", 0), ("seguisym.ttf", 0), ("seguiemj.ttf", 0), ("msyh.ttc", 0), ("YuGothM.ttc", 0), ("malgun.ttf", 0),
    ("Nirmala.ttc", 0), ("Nirmala.ttf", 0), ("LeelawUI.ttf", 0), ("ebrima.ttf", 0), ("gadugi.ttf", 0), ("mmrtext.ttf", 0), ("himalaya.ttf", 0),
];
#[cfg(target_os = "macos")]
const FALLBACK: &[(&str, u32)] = &[
    ("Supplemental/Arial Unicode.ttf", 0), ("Apple Symbols.ttf", 0), ("PingFang.ttc", 0), ("Hiragino Sans GB.ttc", 0), ("AppleSDGothicNeo.ttc", 0),
];
#[cfg(not(any(windows, target_os = "macos")))]
const FALLBACK: &[(&str, u32)] = &[
    ("truetype/dejavu/DejaVuSans.ttf", 0), ("opentype/noto/NotoSansCJK-Regular.ttc", 0), ("truetype/noto/NotoSansSymbols2-Regular.ttf", 0),
    ("truetype/noto/NotoSansArabic-Regular.ttf", 0), ("truetype/noto/NotoSansDevanagari-Regular.ttf", 0), ("truetype/noto/NotoSansThai-Regular.ttf", 0),
];

/// Characters that take no space and are never drawn.
fn invisible(c: char) -> bool {
    matches!(c as u32, 0..=0x1F | 0x7F..=0x9F | 0xAD | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFE00..=0xFE0F | 0xFEFF)
}

const SERIF: &[&str] = &["times new roman", "liberation serif", "dejavu serif", "noto serif", "times", "georgia"];
const SANS: &[&str] = &["arial", "liberation sans", "dejavu sans", "helvetica", "noto sans", "helvetica neue", "segoe ui"];
const MONO: &[&str] = &["courier new", "liberation mono", "dejavu sans mono", "menlo", "noto sans mono", "courier", "consolas"];

/// (family, [regular, bold, italic, bold-italic]) file names under the OS font directory.
#[cfg(windows)]
const KNOWN: &[(&str, [&str; 4])] = &[
    ("times new roman", ["times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"]),
    ("arial", ["arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf"]),
    ("courier new", ["cour.ttf", "courbd.ttf", "couri.ttf", "courbi.ttf"]),
    ("verdana", ["verdana.ttf", "verdanab.ttf", "verdanai.ttf", "verdanaz.ttf"]),
    ("georgia", ["georgia.ttf", "georgiab.ttf", "georgiai.ttf", "georgiaz.ttf"]),
    ("tahoma", ["tahoma.ttf", "tahomabd.ttf", "tahoma.ttf", "tahomabd.ttf"]),
    ("trebuchet ms", ["trebuc.ttf", "trebucbd.ttf", "trebucit.ttf", "trebucbi.ttf"]),
    ("segoe ui", ["segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf", "segoeuiz.ttf"]),
    ("consolas", ["consola.ttf", "consolab.ttf", "consolai.ttf", "consolaz.ttf"]),
];
#[cfg(target_os = "linux")]
const KNOWN: &[(&str, [&str; 4])] = &[
    ("liberation serif", ["truetype/liberation/LiberationSerif-Regular.ttf", "truetype/liberation/LiberationSerif-Bold.ttf", "truetype/liberation/LiberationSerif-Italic.ttf", "truetype/liberation/LiberationSerif-BoldItalic.ttf"]),
    ("liberation sans", ["truetype/liberation/LiberationSans-Regular.ttf", "truetype/liberation/LiberationSans-Bold.ttf", "truetype/liberation/LiberationSans-Italic.ttf", "truetype/liberation/LiberationSans-BoldItalic.ttf"]),
    ("liberation mono", ["truetype/liberation/LiberationMono-Regular.ttf", "truetype/liberation/LiberationMono-Bold.ttf", "truetype/liberation/LiberationMono-Italic.ttf", "truetype/liberation/LiberationMono-BoldItalic.ttf"]),
    ("dejavu serif", ["truetype/dejavu/DejaVuSerif.ttf", "truetype/dejavu/DejaVuSerif-Bold.ttf", "truetype/dejavu/DejaVuSerif.ttf", "truetype/dejavu/DejaVuSerif-Bold.ttf"]),
    ("dejavu sans", ["truetype/dejavu/DejaVuSans.ttf", "truetype/dejavu/DejaVuSans-Bold.ttf", "truetype/dejavu/DejaVuSans.ttf", "truetype/dejavu/DejaVuSans-Bold.ttf"]),
    ("dejavu sans mono", ["truetype/dejavu/DejaVuSansMono.ttf", "truetype/dejavu/DejaVuSansMono-Bold.ttf", "truetype/dejavu/DejaVuSansMono.ttf", "truetype/dejavu/DejaVuSansMono-Bold.ttf"]),
];
#[cfg(target_os = "macos")]
const KNOWN: &[(&str, [&str; 4])] = &[
    ("times new roman", ["Supplemental/Times New Roman.ttf", "Supplemental/Times New Roman Bold.ttf", "Supplemental/Times New Roman Italic.ttf", "Supplemental/Times New Roman Bold Italic.ttf"]),
    ("arial", ["Supplemental/Arial.ttf", "Supplemental/Arial Bold.ttf", "Supplemental/Arial Italic.ttf", "Supplemental/Arial Bold Italic.ttf"]),
    ("courier new", ["Supplemental/Courier New.ttf", "Supplemental/Courier New Bold.ttf", "Supplemental/Courier New Italic.ttf", "Supplemental/Courier New Bold Italic.ttf"]),
    ("georgia", ["Supplemental/Georgia.ttf", "Supplemental/Georgia Bold.ttf", "Supplemental/Georgia Italic.ttf", "Supplemental/Georgia Bold Italic.ttf"]),
    ("verdana", ["Supplemental/Verdana.ttf", "Supplemental/Verdana Bold.ttf", "Supplemental/Verdana Italic.ttf", "Supplemental/Verdana Bold Italic.ttf"]),
];
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
const KNOWN: &[(&str, [&str; 4])] = &[];

fn font_dir() -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())).join("Fonts")
    }
    #[cfg(target_os = "macos")]
    {
        PathBuf::from("/System/Library/Fonts")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        PathBuf::from("/usr/share/fonts")
    }
}

impl Fonts {
    pub fn new() -> Fonts {
        Fonts {
            faces: Vec::new(),
            stacks: Vec::new(),
            by_stack: HashMap::default(),
            by_key: HashMap::default(),
            by_path: HashMap::default(),
            db: None,
            glyphs: HashMap::default(),
            fallback: None,
            web: Vec::new(),
            web_data: HashMap::default(),
            web_faces: HashMap::default(),
            barren: Default::default(),
        }
    }

    fn add_face(&mut self, data: Vec<u8>, index: u32) -> Option<usize> {
        self.add_face_with(data, index, None, false, false)
    }

    fn add_face_with(&mut self, data: Vec<u8>, index: u32, weight: Option<u16>, bold: bool, slant: bool) -> Option<usize> {
        let mut font = FontVec::try_from_vec_and_index(data, index).ok()?;
        if let Some(w) = weight {
            font.set_variation(b"wght", w as f32);
        }
        let upm = font.units_per_em().unwrap_or(1000.0);
        let mut ascii_adv = [0.0; 128];
        let mut ascii_gid = [0u16; 128];
        for c in 32u8..127 {
            let g = font.glyph_id(c as char);
            ascii_gid[c as usize] = g.0;
            ascii_adv[c as usize] = font.h_advance_unscaled(g) / upm;
        }
        let face = Face {
            ascent: font.ascent_unscaled() / upm,
            descent: -font.descent_unscaled() / upm,
            line_gap: font.line_gap_unscaled() / upm,
            upm,
            font,
            ascii_adv,
            ascii_gid,
            bold,
            slant,
        };
        // Reuse the place of a face an earlier page left behind.
        if let Some(i) = self.faces.iter().position(|f| f.is_none()) {
            self.faces[i] = Some(face);
            return Some(i);
        }
        self.faces.push(Some(face));
        Some(self.faces.len() - 1)
    }

    fn load_path(&mut self, path: PathBuf, index: u32) -> Option<usize> {
        if let Some(&i) = self.by_path.get(&(path.clone(), index)) {
            return Some(i);
        }
        let data = std::fs::read(&path).ok()?;
        let i = self.add_face(data, index)?;
        self.by_path.insert((path, index), i);
        Some(i)
    }

    fn find_named(&mut self, family: &str, bold: bool, italic: bool) -> Option<usize> {
        let key = (family.to_string(), bold, italic);
        if let Some(&r) = self.by_key.get(&key) {
            return r;
        }
        let mut found = None;
        if let Some((_, files)) = KNOWN.iter().find(|(n, _)| *n == family) {
            let f = files[(bold as usize) | ((italic as usize) << 1)];
            found = self.load_path(font_dir().join(f), 0);
        }
        if found.is_none() && !matches!(family, "serif" | "sans-serif" | "monospace" | "cursive" | "fantasy" | "system-ui") {
            let db = self.db.get_or_insert_with(|| {
                let mut db = fontdb::Database::new();
                db.load_system_fonts();
                db
            });
            let q = fontdb::Query {
                families: &[fontdb::Family::Name(family)],
                weight: if bold { fontdb::Weight::BOLD } else { fontdb::Weight::NORMAL },
                stretch: fontdb::Stretch::Normal,
                style: if italic { fontdb::Style::Italic } else { fontdb::Style::Normal },
            };
            if let Some(id) = db.query(&q) {
                let src = db.face(id).map(|f| (f.source.clone(), f.index));
                if let Some((fontdb::Source::File(p), index)) = src {
                    found = self.load_path(p, index);
                } else if let Some(data) = db.with_face_data(id, |d, i| (d.to_vec(), i)) {
                    found = self.add_face(data.0, data.1);
                }
            }
        }
        self.by_key.insert(key, found);
        found
    }

    /// The system face for one CSS family name, generic families included.
    fn system_face(&mut self, fam: &str, weight: u16, italic: bool) -> Option<usize> {
        let bold = weight >= 600;
        // Segoe UI has more weights than the usual two.
        #[cfg(windows)]
        if matches!(fam, "segoe ui" | "system-ui" | "ui-sans-serif") {
            let file = match (weight, italic) {
                (..=300, false) => "segoeuil.ttf",
                (..=300, true) => "seguili.ttf",
                (500..=650, false) => "seguisb.ttf",
                (500..=650, true) => "seguisbi.ttf",
                (800.., false) => "seguibl.ttf",
                (800.., true) => "seguibli.ttf",
                _ => "",
            };
            if let Some(i) = Some(file).filter(|f| !f.is_empty()).and_then(|f| self.load_path(font_dir().join(f), 0)) {
                return Some(i);
            }
        }
        // Names that only mean something on a Mac: no need to search the system for them.
        #[cfg(not(target_os = "macos"))]
        if matches!(fam, "-apple-system" | "blinkmacsystemfont") {
            return None;
        }
        {
            let list: &[&str] = match fam {
                "serif" => SERIF,
                "sans-serif" => SANS,
                // The interface font: Segoe UI on Windows.
                #[cfg(target_os = "macos")]
                "-apple-system" | "blinkmacsystemfont" => SANS,
                "system-ui" | "ui-sans-serif" => &["segoe ui", "cantarell", "ubuntu", "arial", "liberation sans", "dejavu sans"],
                "monospace" | "ui-monospace" => MONO,
                "cursive" | "fantasy" => SANS,
                "helvetica" => &["helvetica", "arial", "liberation sans", "dejavu sans"],
                "times" => &["times", "times new roman", "liberation serif", "dejavu serif"],
                "courier" => &["courier new", "liberation mono", "dejavu sans mono", "courier"],
                _ => &[],
            };
            if list.is_empty() {
                if let Some(i) = self.find_named(fam, bold, italic) {
                    return Some(i);
                }
            } else {
                for cand in list {
                    if let Some(i) = self.find_named(cand, bold, italic) {
                        return Some(i);
                    }
                }
            }
        }
        None
    }

    /// The face used when no family in the list exists.
    fn default_face(&mut self, bold: bool, italic: bool) -> usize {
        for cand in SERIF.iter().chain(SANS) {
            if let Some(i) = self.find_named(cand, bold, italic) {
                return i;
            }
        }
        if let Some(f) = self.fallback {
            return f;
        }
        // Last resort: any font on the system.
        let db = self.db.get_or_insert_with(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            db
        });
        let any: Vec<(fontdb::Source, u32)> = db.faces().map(|f| (f.source.clone(), f.index)).collect();
        for (src, index) in any {
            if let fontdb::Source::File(p) = src {
                if let Some(i) = self.load_path(p, index) {
                    self.fallback = Some(i);
                    return i;
                }
            }
        }
        panic!("no usable fonts found on this system");
    }

    // ── web fonts ──

    /// Forget the last page's web fonts and everything resolved for it.
    pub fn new_page(&mut self) {
        let gone: Vec<usize> = self.web_faces.drain().map(|(_, i)| i).collect();
        if !gone.is_empty() {
            self.glyphs.retain(|k, _| !gone.contains(&(k.0 as usize)));
            for i in gone {
                self.faces[i] = None;
            }
        }
        self.web.clear();
        self.web_data.clear();
        self.stacks.clear();
        self.by_stack.clear();
    }

    /// Set the page's `@font-face` rules, keeping what is loaded.
    pub fn set_web(&mut self, rules: Vec<FontRule>) {
        if self.web.len() == rules.len() && self.web.iter().zip(&rules).all(|(w, r)| w.rule == *r) {
            return;
        }
        let mut old = std::mem::take(&mut self.web);
        self.web = rules
            .into_iter()
            .map(|rule| match old.iter().position(|w| w.rule == rule) {
                Some(i) => old.swap_remove(i),
                None => WebFace { rule, loaded: None, failed: false },
            })
            .collect();
        // Text laid out before keeps the stacks it refers to; new lookups make new ones.
        self.by_stack.clear();
    }

    /// The `@font-face` rules of a family that best match a weight and slant.
    fn web_matches(&self, family: &str, weight: u16, italic: bool) -> Vec<usize> {
        let all: Vec<usize> = (0..self.web.len()).filter(|&i| self.web[i].rule.family == family).collect();
        let slanted = all.iter().any(|&i| self.web[i].rule.italic == italic);
        let styled = all.into_iter().filter(|&i| !slanted || self.web[i].rule.italic == italic);
        // How far a face's weight is from the one asked for, in the order CSS prefers them.
        let distance = |(lo, hi): (u16, u16)| -> u32 {
            let (w, lo, hi) = (weight as u32, lo as u32, hi as u32);
            if lo <= w && w <= hi {
                return 0;
            }
            let (above, gap) = if lo > w { (true, lo - w) } else { (false, w - hi) };
            let first = match w {
                400..=500 => above && lo <= 500,
                0..=399 => !above,
                _ => above,
            };
            let second = (400..=500).contains(&w) && !above;
            gap + if first { 0 } else if second { 1000 } else { 2000 }
        };
        let mut best = u32::MAX;
        let mut out = Vec::new();
        for i in styled {
            let d = distance(self.web[i].rule.weight);
            if d < best {
                best = d;
                out.clear();
            }
            if d == best {
                out.push(i);
            }
        }
        // Where ranges overlap, the rule that comes last wins.
        out.reverse();
        out
    }

    /// The faces still to be loaded for text in these families: ASCII, and the characters given.
    pub fn web_needed(&self, families: &[String], weight: u16, italic: bool, chars: &crate::map::HashSet<char>, out: &mut Vec<usize>) {
        for fam in families {
            for i in self.web_matches(fam, weight, italic) {
                let w = &self.web[i];
                let needed = w.rule.ranges.is_empty() || w.rule.ranges.iter().any(|&(a, b)| (a <= 0x7E && b >= 0x21) || chars.iter().any(|&c| (a..=b).contains(&(c as u32))));
                if needed && w.loaded.is_none() && !w.failed {
                    out.push(i);
                }
            }
        }
    }

    pub fn web_source(&self, i: usize, n: usize) -> Option<Source> {
        self.web[i].rule.sources.get(n).cloned()
    }

    /// Whether a font file has been fetched, and if so whether it can be used.
    pub fn web_known(&self, url: &str) -> Option<bool> {
        self.web_data.get(url).map(|d| d.is_some())
    }

    pub fn remember(&mut self, url: String, data: Option<Vec<u8>>) {
        let good = data.filter(|d| ab_glyph::FontRef::try_from_slice_and_index(d, 0).is_ok());
        self.web_data.insert(url, good);
    }

    /// Settle a web face: its data came from `url`, or it cannot be loaded.
    pub fn provide(&mut self, i: usize, url: Option<String>) {
        self.web[i].failed = url.is_none();
        self.web[i].loaded = url.map(Loaded::Data);
        self.by_stack.clear();
    }

    /// Settle a web face with a font installed on the system, if there is one of that name.
    pub fn provide_local(&mut self, i: usize, name: &str) -> bool {
        let rule = &self.web[i].rule;
        let (bold, italic) = (rule.weight.0 >= 600, rule.italic);
        let found = self.find_named(name, bold, italic);
        if let Some(f) = found {
            self.web[i].loaded = Some(Loaded::Face(f));
            self.by_stack.clear();
        }
        found.is_some()
    }

    /// The face for a loaded web font at a weight and slant.
    fn web_face(&mut self, i: usize, weight: u16, italic: bool) -> Option<usize> {
        let w = &self.web[i];
        let url = match w.loaded.clone()? {
            Loaded::Face(f) => return Some(f),
            Loaded::Data(url) => url,
        };
        let (lo, hi) = w.rule.weight;
        let variation = (lo != hi).then(|| weight.clamp(lo, hi));
        let bold = weight >= 600 && hi < 600;
        let slant = italic && !w.rule.italic;
        let key = (url, variation.unwrap_or(0), bold, slant);
        if let Some(&f) = self.web_faces.get(&key) {
            return Some(f);
        }
        let data = self.web_data.get(&key.0)?.clone()?;
        let f = self.add_face_with(data, 0, variation, bold, slant)?;
        self.web_faces.insert(key, f);
        Some(f)
    }

    // ── lookup ──

    /// Resolve a CSS font-family list to a stack of faces.
    pub fn resolve(&mut self, families: &[String], weight: u16, italic: bool) -> usize {
        // System families come in few weights, so there is no need to tell the others apart.
        let weight = if !self.web.is_empty() {
            weight
        } else {
            match weight {
                0..=300 => 300,
                301..=499 => 400,
                500..=599 => 500,
                600..=650 => 600,
                651..=799 => 700,
                _ => 900,
            }
        };
        let key = (families.to_vec(), weight, italic);
        if let Some(&i) = self.by_stack.get(&key) {
            return i;
        }
        let mut stack = Stack { families: families.to_vec(), weight, italic, faces: Vec::new(), looked: 0, primary: usize::MAX, ascii: [(u32::MAX, 0, 0.0); 128], other: HashMap::default() };
        // Look through the families until every ASCII character has a glyph.
        let mut missing = 95;
        while missing > 0 && self.look_further(&mut stack) {
            missing = self.fill_ascii(&mut stack);
        }
        if stack.primary == usize::MAX || missing > 0 {
            let f = self.default_face(weight >= 600, italic);
            stack.faces.push((f, None));
            self.fill_ascii(&mut stack);
            if stack.primary == usize::MAX {
                stack.primary = f;
            }
        }
        for c in 32..127 {
            if stack.ascii[c].0 == u32::MAX {
                stack.ascii[c] = (stack.primary as u32, 0, self.faces[stack.primary].as_ref().map_or(0.0, |f| f.ascii_adv[c]));
            }
        }
        self.stacks.push(stack);
        self.by_stack.insert(key, self.stacks.len() - 1);
        self.stacks.len() - 1
    }

    /// Add the faces of the next family in the list. False when there are no more.
    fn look_further(&mut self, stack: &mut Stack) -> bool {
        let Some(fam) = stack.families.get(stack.looked).cloned() else { return false };
        stack.looked += 1;
        let web = self.web_matches(&fam, stack.weight, stack.italic);
        if web.is_empty() {
            if let Some(f) = self.system_face(&fam, stack.weight, stack.italic) {
                stack.faces.push((f, None));
            }
        }
        for i in web {
            if let Some(f) = self.web_face(i, stack.weight, stack.italic) {
                let ranges = self.web[i].rule.ranges.clone();
                stack.faces.push((f, (!ranges.is_empty()).then_some(ranges)));
            }
        }
        true
    }

    /// Find the ASCII characters among the stack's faces; returns how many are missing.
    fn fill_ascii(&self, stack: &mut Stack) -> usize {
        let mut missing = 0;
        for c in 32..127usize {
            if stack.ascii[c].0 != u32::MAX {
                continue;
            }
            let hit = stack.faces.iter().find_map(|(f, ranges)| {
                let face = self.faces[*f].as_ref()?;
                (face.ascii_gid[c] != 0 && in_ranges(ranges, c as u32)).then(|| (*f as u32, face.ascii_gid[c], face.ascii_adv[c]))
            });
            match hit {
                Some(h) => {
                    if c == 32 && stack.primary == usize::MAX {
                        stack.primary = h.0 as usize;
                    }
                    stack.ascii[c] = h;
                }
                None => missing += 1,
            }
        }
        missing
    }

    fn glyph_in(&self, f: usize, ch: char) -> Option<(u32, u16, f32)> {
        let face = self.faces[f].as_ref()?;
        let g = face.font.glyph_id(ch);
        (g.0 != 0).then(|| (f as u32, g.0, face.font.h_advance_unscaled(g) / face.upm))
    }

    /// The face, glyph and advance (in em units) for a character.
    #[inline]
    fn find(&mut self, stack: usize, ch: char) -> (u32, u16, f32) {
        let c = ch as usize;
        if (32..127).contains(&c) {
            return self.stacks[stack].ascii[c];
        }
        if ch == '\u{A0}' {
            return self.stacks[stack].ascii[32];
        }
        if let Some(&hit) = self.stacks[stack].other.get(&ch) {
            return hit;
        }
        let hit = self.find_slow(stack, ch);
        self.stacks[stack].other.insert(ch, hit);
        hit
    }

    fn find_slow(&mut self, stack: usize, ch: char) -> (u32, u16, f32) {
        let primary = self.stacks[stack].primary;
        if invisible(ch) {
            return (primary as u32, 0, 0.0);
        }
        let mut seen = 0;
        loop {
            while let Some((f, ranges)) = self.stacks[stack].faces.get(seen) {
                seen += 1;
                if in_ranges(ranges, ch as u32) {
                    if let Some(hit) = self.glyph_in(*f, ch) {
                        return hit;
                    }
                }
            }
            // The rest of the page's own list, then fonts the system has for other scripts.
            let mut s = std::mem::replace(&mut self.stacks[stack], Stack { families: Vec::new(), weight: 400, italic: false, faces: Vec::new(), looked: 0, primary, ascii: [(0, 0, 0.0); 128], other: HashMap::default() });
            let more = self.look_further(&mut s);
            self.stacks[stack] = s;
            if !more {
                break;
            }
        }
        // Private-use characters mean nothing outside the font they were made for.
        let private = matches!(ch as u32, 0xE000..=0xF8FF | 0xF0000..);
        let block = ch as u32 >> 7;
        if !private && !self.barren.contains(&block) {
            for (name, index) in FALLBACK {
                if let Some(hit) = self.load_path(font_dir().join(name), *index).and_then(|f| self.glyph_in(f, ch)) {
                    return hit;
                }
            }
            #[cfg(not(windows))]
            {
                let db = self.db.get_or_insert_with(system_fonts);
                let ids: Vec<fontdb::ID> = db.faces().map(|f| f.id).collect();
                for id in ids {
                    let has = db.with_face_data(id, |d, i| ab_glyph::FontRef::try_from_slice_and_index(d, i).is_ok_and(|f| f.glyph_id(ch).0 != 0));
                    let source = db.face(id).map(|f| (f.source.clone(), f.index));
                    if let (Some(true), Some((fontdb::Source::File(p), index))) = (has, source) {
                        if let Some(hit) = self.load_path(p, index).and_then(|f| self.glyph_in(f, ch)) {
                            return hit;
                        }
                        break;
                    }
                }
            }
            self.barren.insert(block);
        }
        let adv = self.faces[primary].as_ref().map_or(0.5, |f| f.font.h_advance_unscaled(GlyphId(0)) / f.upm);
        (primary as u32, 0, adv)
    }

    /// The face whose metrics a stack's lines take.
    pub fn face(&self, stack: usize) -> &Face {
        self.faces[self.stacks[stack].primary].as_ref().expect("the face of a live stack")
    }

    pub fn advance(&mut self, stack: usize, px: f32, ch: char) -> f32 {
        self.find(stack, ch).2 * px
    }

    pub fn measure(&mut self, stack: usize, px: f32, text: &str) -> f32 {
        let mut w = 0.0;
        for ch in text.chars() {
            w += self.find(stack, ch).2;
        }
        w * px
    }

    /// The outlines of a line of text whose baseline starts at (x, y), added to `out`; answers how
    /// wide it is. `scale` is how many pixels a unit is drawn at.
    #[allow(clippy::too_many_arguments)]
    pub fn shape(&mut self, stack: usize, px: f32, text: &str, at: (f32, f32), spacing: f32, scale: f32, out: &mut Vec<(Vec<(f32, f32)>, bool)>) -> f32 {
        use ab_glyph::OutlineCurve::*;
        let mut pen = at.0;
        for ch in text.chars() {
            let (face, gid, adv) = self.find(stack, ch);
            let outline = self.faces[face as usize].as_ref().filter(|_| adv != 0.0 || gid != 0).and_then(|f| Some((f, f.font.outline(GlyphId(gid))?)));
            if let Some((f, o)) = outline {
                let k = px / f.upm;
                let lean = if f.slant { 0.25 } else { 0.0 };
                let to = |p: ab_glyph::Point| (pen + (p.x + p.y * lean) * k, at.1 - p.y * k);
                let mut pb = crate::vector::PathBuilder::new(scale);
                for c in o.curves {
                    let (a, b) = match c {
                        Line(a, b) | Quad(a, _, b) | Cubic(a, _, _, b) => (to(a), to(b)),
                    };
                    if pb.cur.is_empty() || crate::vector::dist(pb.last(), a) > k {
                        pb.finish(true);
                        pb.cur.push(a);
                    }
                    match c {
                        Line(..) => pb.line_to(b),
                        Quad(_, c, _) => pb.quad(to(c), b),
                        Cubic(_, c, d, _) => pb.cubic(to(c), to(d), b),
                    }
                }
                pb.finish(true);
                if f.bold {
                    let more: Vec<_> = pb.contours.iter().map(|(c, z)| (c.iter().map(|p| (p.0 + px / 24.0, p.1)).collect(), *z)).collect();
                    out.extend(more);
                }
                out.extend(pb.contours);
            }
            pen += adv * px + spacing;
        }
        pen - at.0
    }

    /// Rasterise (or fetch from cache) the glyph for `ch` at `px` em size.
    pub fn glyph(&mut self, stack: usize, px: f32, ch: char) -> &Glyph {
        let (face, gid, adv) = self.find(stack, ch);
        let key = (face, gid, px.to_bits());
        let blank = adv == 0.0 && gid == 0;
        let faces = &self.faces;
        self.glyphs.entry(key).or_insert_with(|| {
            let empty = Glyph { w: 0, h: 0, left: 0, top: 0, cov: Vec::new() };
            let Some(f) = faces[face as usize].as_ref().filter(|_| !blank) else { return empty };
            let scale = PxScale::from(px * f.font.height_unscaled() / f.upm);
            let g = GlyphId(gid).with_scale_and_position(scale, ab_glyph::point(0.0, 0.0));
            let outlined = if f.slant {
                f.font.outline(GlyphId(gid)).map(|mut o| {
                    // Lean to the right by about 14 degrees, as browsers do.
                    let lean = |p: &mut ab_glyph::Point| p.x += p.y * 0.25;
                    for c in &mut o.curves {
                        match c {
                            ab_glyph::OutlineCurve::Line(a, b) => [a, b].into_iter().for_each(lean),
                            ab_glyph::OutlineCurve::Quad(a, b, c) => [a, b, c].into_iter().for_each(lean),
                            ab_glyph::OutlineCurve::Cubic(a, b, c, d) => [a, b, c, d].into_iter().for_each(lean),
                        }
                    }
                    let h = (o.bounds.max.y.abs().max(o.bounds.min.y.abs())) * 0.25;
                    o.bounds.min.x -= h;
                    o.bounds.max.x += h;
                    let k = f.font.as_scaled(scale);
                    use ab_glyph::ScaleFont;
                    ab_glyph::OutlinedGlyph::new(g, o, ab_glyph::PxScaleFactor { horizontal: k.h_scale_factor(), vertical: k.v_scale_factor() })
                })
            } else {
                f.font.outline_glyph(g)
            };
            let Some(o) = outlined else { return empty };
            let b = o.px_bounds();
            let (w, h) = (b.width().ceil() as usize, b.height().ceil() as usize);
            let mut cov = vec![0u8; w * h];
            o.draw(|x, y, c| {
                let i = y as usize * w + x as usize;
                if i < cov.len() {
                    cov[i] = (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            });
            let (left, top) = (b.min.x.floor() as i32, b.min.y.floor() as i32);
            if !f.bold || w == 0 {
                return Glyph { w, h, left, top, cov };
            }
            // Thicken the strokes sideways by about a twenty-fourth of the size.
            let extra = (px / 24.0).max(0.5);
            let (whole, part) = (extra.floor() as usize, extra.fract());
            let wide = w + whole + 1;
            let mut out = vec![0u8; wide * h];
            for y in 0..h {
                for x in 0..w {
                    let c = cov[y * w + x];
                    if c == 0 {
                        continue;
                    }
                    for k in 0..=whole + 1 {
                        let v = if k <= whole { c } else { (c as f32 * part) as u8 };
                        if let Some(d) = out[y * wide..(y + 1) * wide].get_mut(x + k) {
                            *d = (*d).max(v);
                        }
                    }
                }
            }
            Glyph { w: wide, h, left, top, cov: out }
        })
    }
}

fn in_ranges(ranges: &Option<Rc<[(u32, u32)]>>, c: u32) -> bool {
    ranges.as_ref().is_none_or(|r| r.iter().any(|&(a, b)| (a..=b).contains(&c)))
}

#[cfg(not(windows))]
fn system_fonts() -> fontdb::Database {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    db
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::map::HashSet;

    /// A font file this machine has: the one plain serif text is set in.
    pub(crate) fn a_font_file() -> PathBuf {
        let mut fonts = Fonts::new();
        let stack = fonts.resolve(&["serif".to_string()], 400, false);
        let primary = fonts.stacks[stack].primary;
        fonts.by_path.iter().find(|&(_, &face)| face == primary).expect("a serif font that is a file").0.0.clone()
    }

    fn rule(family: &str, weight: (u16, u16), italic: bool, ranges: &[(u32, u32)], url: &str) -> FontRule {
        FontRule { family: family.into(), sources: vec![Source::Url(url.into())], weight, italic, ranges: ranges.into() }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// CSS Fonts 4, 5.2: the weight asked for, or else the nearest in an order that depends on it.
    #[test]
    fn the_face_nearest_in_weight_is_chosen_as_css_orders_them() {
        let mut fonts = Fonts::new();
        fonts.set_web(vec![
            rule("f", (300, 300), false, &[], "f300"),
            rule("f", (500, 500), false, &[], "f500"),
            rule("f", (600, 600), false, &[], "f600"),
            rule("f", (900, 900), false, &[], "f900"),
            rule("g", (300, 300), false, &[], "g300"),
            rule("g", (600, 600), false, &[], "g600"),
            rule("h", (400, 400), false, &[], "h400"),
            rule("h", (700, 700), false, &[], "h700"),
            rule("v", (300, 300), false, &[], "v300"),
            rule("v", (350, 800), false, &[], "v350-800"),
        ]);
        let chosen = |family: &str, weight: u16| -> Vec<String> {
            fonts.web_matches(family, weight, false).into_iter().map(|i| match &fonts.web[i].rule.sources[0] {
                Source::Url(u) => u.clone(),
                Source::Local(n) => n.clone(),
            }).collect()
        };
        // From 400 to 500: upwards as far as 500 first, then downwards, then upwards beyond.
        assert_eq!(chosen("f", 400), ["f500"]);
        assert_eq!(chosen("f", 450), ["f500"]);
        assert_eq!(chosen("f", 500), ["f500"]);
        assert_eq!(chosen("g", 400), ["g300"]);
        assert_eq!(chosen("g", 500), ["g300"]);
        assert_eq!(chosen("h", 500), ["h400"]);
        assert_eq!(chosen("h", 450), ["h400"]);
        // Below 400: downwards first, then upwards.
        assert_eq!(chosen("f", 350), ["f300"]);
        assert_eq!(chosen("f", 200), ["f300"]);
        assert_eq!(chosen("h", 100), ["h400"]);
        // Above 500: upwards first, then downwards.
        assert_eq!(chosen("f", 550), ["f600"]);
        assert_eq!(chosen("f", 700), ["f900"]);
        assert_eq!(chosen("f", 1000), ["f900"]);
        assert_eq!(chosen("h", 600), ["h700"]);
        assert_eq!(chosen("h", 900), ["h700"]);
        // A face that covers a range of weights has every weight within it.
        assert_eq!(chosen("v", 400), ["v350-800"]);
        assert_eq!(chosen("v", 800), ["v350-800"]);
        assert_eq!(chosen("v", 300), ["v300"]);
        assert_eq!(chosen("v", 900), ["v350-800"]);
        assert_eq!(chosen("nothing", 400), [] as [&str; 0]);
    }

    #[test]
    fn a_slanted_face_is_chosen_for_slanted_text_where_there_is_one() {
        let mut fonts = Fonts::new();
        fonts.set_web(vec![
            rule("both", (400, 400), false, &[], "upright"),
            rule("both", (400, 400), true, &[], "italic"),
            rule("one", (400, 400), false, &[], "only"),
            rule("parts", (400, 400), false, &[(0, 0xFF)], "latin"),
            rule("parts", (400, 400), false, &[(0x370, 0x3FF)], "greek"),
        ]);
        assert_eq!(fonts.web_matches("both", 400, true), [1]);
        assert_eq!(fonts.web_matches("both", 400, false), [0]);
        assert_eq!(fonts.web_matches("one", 400, true), [2], "to be slanted in the drawing");
        // Faces of one weight that are for different characters are all taken, the last first.
        assert_eq!(fonts.web_matches("parts", 400, false), [4, 3]);
    }

    #[test]
    fn only_faces_whose_characters_are_written_are_needed() {
        let mut fonts = Fonts::new();
        fonts.set_web(vec![
            rule("parts", (400, 400), false, &[(0, 0xFF)], "latin"),
            rule("parts", (400, 400), false, &[(0x370, 0x3FF)], "greek"),
            rule("parts", (400, 400), false, &[(0x400, 0x4FF)], "cyrillic"),
            rule("whole", (400, 400), false, &[], "whole"),
        ]);
        let needed = |fonts: &Fonts, families: &[&str], text: &str| {
            let mut out = Vec::new();
            fonts.web_needed(&names(families), 400, false, &text.chars().collect::<HashSet<char>>(), &mut out);
            out.sort();
            out
        };
        assert_eq!(needed(&fonts, &["parts"], ""), [0], "letters and digits are always expected");
        assert_eq!(needed(&fonts, &["parts"], "\u{3b1}"), [0, 1]);
        assert_eq!(needed(&fonts, &["parts", "whole"], "\u{416}"), [0, 2, 3]);
        assert_eq!(needed(&fonts, &["serif"], "\u{3b1}"), [] as [usize; 0]);
        // What has arrived, and what never will, is not asked for again.
        fonts.provide(0, None);
        fonts.remember("whole".into(), None);
        fonts.provide(3, Some("whole".into()));
        assert_eq!(needed(&fonts, &["parts", "whole"], "\u{3b1}"), [1]);
        // The same rules set again keep what is known of them; a changed one starts afresh.
        fonts.set_web(vec![
            rule("parts", (400, 400), false, &[(0, 0xFF)], "latin"),
            rule("parts", (400, 400), false, &[(0x370, 0x3FF)], "greek"),
            rule("whole", (400, 400), false, &[], "another"),
        ]);
        assert_eq!(needed(&fonts, &["parts", "whole"], "\u{3b1}"), [1, 2]);
        assert_eq!(fonts.web_source(2, 0), Some(Source::Url("another".into())));
        assert_eq!(fonts.web_source(2, 1), None);
    }

    #[test]
    fn a_font_that_came_is_used_and_one_that_did_not_is_passed_over() {
        let data = std::fs::read(a_font_file()).unwrap();
        let mut fonts = Fonts::new();
        fonts.set_web(vec![rule("mine", (400, 400), false, &[], "u:font"), rule("gone", (400, 400), false, &[], "u:gone"), rule("junk", (400, 400), false, &[], "u:junk")]);
        assert_eq!(fonts.web_known("u:font"), None);
        fonts.remember("u:font".into(), Some(data.clone()));
        fonts.remember("u:gone".into(), None);
        fonts.remember("u:junk".into(), Some(b"wOF2 but nothing of the kind".to_vec()));
        assert_eq!((fonts.web_known("u:font"), fonts.web_known("u:gone"), fonts.web_known("u:junk")), (Some(true), Some(false), Some(false)));
        fonts.provide(0, Some("u:font".into()));
        fonts.provide(1, None);
        fonts.provide(2, None);

        let mono = fonts.resolve(&names(&["monospace"]), 400, false);
        let plain = fonts.resolve(&names(&["mine", "monospace"]), 400, false);
        assert_ne!(fonts.stacks[plain].primary, fonts.stacks[mono].primary);
        assert_eq!(fonts.resolve(&names(&["mine", "monospace"]), 400, false), plain, "what was asked before is not worked out again");
        for family in ["gone", "junk"] {
            let s = fonts.resolve(&names(&[family, "monospace"]), 400, false);
            assert_eq!(fonts.stacks[s].primary, fonts.stacks[mono].primary, "{family}");
        }
        // The same letters as the file they came from.
        let serif = fonts.resolve(&names(&["serif"]), 400, false);
        assert_eq!(fonts.measure(plain, 20.0, "Hello, world"), fonts.measure(serif, 20.0, "Hello, world"));
        assert!(fonts.measure(plain, 20.0, "Hello, world") != fonts.measure(mono, 20.0, "Hello, world"));
        let face = fonts.face(plain);
        assert!(face.ascent > 0.5 && face.descent > 0.0 && face.ascent + face.descent + face.line_gap < 2.0);
    }

    #[test]
    fn a_family_with_one_face_is_thickened_and_leant_for_bold_and_italic() {
        let data = std::fs::read(a_font_file()).unwrap();
        let mut fonts = Fonts::new();
        fonts.set_web(vec![rule("mine", (400, 400), false, &[], "u:font")]);
        fonts.remember("u:font".into(), Some(data));
        fonts.provide(0, Some("u:font".into()));
        let list = names(&["mine"]);
        let (plain, bold, leant) = (fonts.resolve(&list, 400, false), fonts.resolve(&list, 700, false), fonts.resolve(&list, 400, true));
        assert_eq!((fonts.face(plain).bold, fonts.face(plain).slant), (false, false));
        assert_eq!((fonts.face(bold).bold, fonts.face(bold).slant), (true, false));
        assert_eq!((fonts.face(leant).bold, fonts.face(leant).slant), (false, true));
        // Neither changes how far apart the letters stand.
        assert_eq!(fonts.measure(bold, 24.0, "Hill"), fonts.measure(plain, 24.0, "Hill"));
        assert_eq!(fonts.measure(leant, 24.0, "Hill"), fonts.measure(plain, 24.0, "Hill"));

        let size = |g: &Glyph| (g.w, g.h, g.left, g.top);
        let l = size(fonts.glyph(plain, 24.0, 'l'));
        let thick = size(fonts.glyph(bold, 24.0, 'l'));
        let slanted = size(fonts.glyph(leant, 24.0, 'l'));
        assert_eq!(thick, (l.0 + 2, l.1, l.2, l.3), "a twenty-fourth of the size wider, and a pixel for the part of one");
        assert!(slanted.0 > l.0 && slanted.1 == l.1, "{slanted:?} against {l:?}");
        let ink = |g: &Glyph| g.cov.iter().map(|&c| c as u32).sum::<u32>();
        assert!(ink(fonts.glyph(bold, 24.0, 'l')) > ink(fonts.glyph(plain, 24.0, 'l')));
        assert_eq!(size(fonts.glyph(plain, 24.0, ' ')), (0, 0, 0, 0));
        assert_eq!(size(fonts.glyph(plain, 24.0, '\u{200B}')), (0, 0, 0, 0));

        // The outlines say the same.
        let mut drawn = |stack: usize| {
            let mut out = Vec::new();
            let wide = fonts.shape(stack, 24.0, "l l", (100.0, 50.0), 3.0, 1.0, &mut out);
            let xs = out.iter().flat_map(|(c, _)| c.iter().map(|p| p.0));
            let (left, right) = xs.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
            let top = out.iter().flat_map(|(c, _)| c.iter().map(|p| p.1)).fold(f32::MAX, f32::min);
            (wide, out.len(), left, right, top)
        };
        let (wide, parts, left, right, top) = drawn(plain);
        assert!(left >= 100.0 && right <= 100.0 + wide && top < 50.0 && top > 26.0, "{left} {right} {top}");
        let (bold_wide, bold_parts, _, bold_right, _) = drawn(bold);
        assert_eq!((bold_wide, bold_parts), (wide, parts * 2), "each stroke drawn twice, the second a little to the right");
        assert!((bold_right - right - 1.0).abs() < 0.01);
        let (leant_wide, leant_parts, _, leant_right, leant_top) = drawn(leant);
        assert_eq!((leant_wide, leant_parts, leant_top), (wide, parts, top));
        assert!(leant_right > right + 2.0, "the top of a letter leans a quarter of its height to the right");
    }

    #[test]
    fn a_face_gives_only_the_characters_it_is_for() {
        let data = std::fs::read(a_font_file()).unwrap();
        let mut fonts = Fonts::new();
        fonts.set_web(vec![rule("capitals", (400, 400), false, &[(0x41, 0x5A), (0xC0, 0xDE)], "u:font")]);
        fonts.remember("u:font".into(), Some(data));
        fonts.provide(0, Some("u:font".into()));
        let mono = fonts.resolve(&names(&["monospace"]), 400, false);
        let other = fonts.stacks[mono].primary as u32;
        let stack = fonts.resolve(&names(&["capitals", "monospace"]), 400, false);
        let from = |fonts: &mut Fonts, c: char| fonts.find(stack, c).0;
        assert_ne!(from(&mut fonts, 'A'), other);
        assert_eq!(from(&mut fonts, 'a'), other);
        assert_eq!(from(&mut fonts, '1'), other);
        assert_ne!(from(&mut fonts, '\u{C9}'), other);
        assert_eq!(from(&mut fonts, '\u{E9}'), other);
        assert_eq!(fonts.stacks[stack].primary as u32, other, "the line's measures come from the face that has the space");
    }

    #[test]
    fn a_new_page_leaves_the_last_ones_fonts_behind() {
        let data = std::fs::read(a_font_file()).unwrap();
        let mut fonts = Fonts::new();
        let list = names(&["mine", "serif"]);
        let page = |fonts: &mut Fonts| {
            fonts.set_web(vec![rule("mine", (400, 400), false, &[], "u:font")]);
            fonts.remember("u:font".into(), Some(data.clone()));
            fonts.provide(0, Some("u:font".into()));
            let stacks = [fonts.resolve(&list, 400, false), fonts.resolve(&list, 700, false)];
            fonts.glyph(stacks[0], 16.0, 'a');
            fonts.glyph(stacks[1], 16.0, 'a');
            stacks
        };
        assert_eq!(page(&mut fonts), [0, 1]);
        let (faces, glyphs) = (fonts.faces.len(), fonts.glyphs.len());
        assert_eq!((fonts.faces.iter().flatten().count(), glyphs), (2, 2));
        fonts.new_page();
        assert_eq!((fonts.faces.iter().flatten().count(), fonts.glyphs.len(), fonts.web_known("u:font")), (0, 0, None));
        let s = fonts.resolve(&names(&["serif"]), 400, false);
        assert_eq!(s, 0, "stacks are counted from the start again");
        let serif = fonts.stacks[s].primary;
        fonts.new_page();
        // The places of the faces that went are filled again; the system's stay where they are.
        assert_eq!(page(&mut fonts), [0, 1]);
        assert_eq!(fonts.faces.len(), faces + 1);
        let again = fonts.resolve(&names(&["serif"]), 400, false);
        assert_eq!(fonts.stacks[again].primary, serif);
    }

    #[test]
    fn text_is_measured_letter_by_letter() {
        let mut fonts = Fonts::new();
        let serif = fonts.resolve(&names(&["serif"]), 400, false);
        let (a, b) = (fonts.advance(serif, 10.0, 'a'), fonts.advance(serif, 10.0, 'W'));
        assert!(a > 2.0 && b > a && b < 12.0, "{a} {b}");
        assert!((fonts.measure(serif, 10.0, "aWa") - (a + b + a)).abs() < 1e-4);
        assert_eq!(fonts.measure(serif, 20.0, "aWa"), fonts.measure(serif, 10.0, "aWa") * 2.0);
        assert_eq!(fonts.measure(serif, 10.0, ""), 0.0);
        // A space that does not break is as wide as one that does.
        assert_eq!(fonts.advance(serif, 10.0, '\u{A0}'), fonts.advance(serif, 10.0, ' '));
        // Marks that only steer the text take no room and are not drawn.
        assert_eq!(fonts.measure(serif, 10.0, "\u{200B}\u{AD}\u{FEFF}\u{200E}\u{202A}\u{2060}\u{FE0F}\u{7}"), 0.0);
        let mut out = Vec::new();
        assert_eq!(fonts.shape(serif, 10.0, "\u{200B}\u{AD}", (0.0, 0.0), 0.0, 1.0, &mut out), 0.0);
        assert!(out.is_empty());
        // A character no font has, of the kind fonts make up for themselves, is the missing glyph of the first.
        let (face, glyph, _) = fonts.find(serif, '\u{F0000}');
        assert_eq!((face as usize, glyph), (fonts.stacks[serif].primary, 0));

        // In a fixed-pitch font every letter is as wide as every other.
        let mono = fonts.resolve(&names(&["monospace"]), 400, false);
        assert_eq!(fonts.advance(mono, 10.0, 'i'), fonts.advance(mono, 10.0, 'W'));
        // A family nobody has falls back to the next, and in the end to the default.
        let fallen = fonts.resolve(&names(&["no such family at all", "monospace"]), 400, false);
        assert_eq!(fonts.stacks[fallen].primary, fonts.stacks[mono].primary);
        let lost = fonts.resolve(&names(&["no such family at all"]), 400, false);
        assert_eq!(fonts.stacks[lost].primary, fonts.stacks[serif].primary);
        // System families come in few weights: nearby ones are one and the same.
        assert_eq!(fonts.resolve(&names(&["serif"]), 450, false), serif);
        assert_ne!(fonts.resolve(&names(&["serif"]), 700, false), serif);
        assert_eq!(fonts.resolve(&names(&["serif"]), 700, false), fonts.resolve(&names(&["serif"]), 760, false));
    }
}
