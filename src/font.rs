//! Font loading, metrics and glyph rasterisation.
//!
//! Start-up cost matters: well-known families are loaded straight from their
//! usual file locations, and the (slow) system font scan only happens the
//! first time a page asks for a family we cannot find that way.

use crate::css::Color;
use crate::look::{Look, Small};
use crate::shape::{Item, Plan};
use crate::webfont::{Coming, FontRule, Source, Stage};
use ab_glyph::{Font, FontVec, GlyphId, PxScale, VariableFont};
use crate::map::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub struct Face {
    font: FontVec,
    upm: f32,
    pub ascent: f32,  // in em units
    pub descent: f32, // positive, in em units
    pub line_gap: f32,
    ascii_adv: [f32; 128], // in em units
    ascii_gid: [u16; 128],
    /// Its place in its file, and the weight a variable font was set to: what its tables are read with.
    index: u32,
    wght: Option<f32>,
    /// Has it glyphs in colours of their own?
    colour: bool,
    /// How much closer pairs of its letters stand, once somebody asked.
    kern: Option<Kern>,
    /// Drawn heavier or slanted, for a family that has no such face of its own.
    bold: bool,
    slant: bool,
}

impl Face {
    /// The tables of the font.
    fn tables(&self) -> Option<ttf_parser::Face<'_>> {
        let mut t = ttf_parser::Face::parse(self.font.as_slice(), self.index).ok()?;
        if let Some(w) = self.wght {
            t.set_variation(ttf_parser::Tag::from_bytes(b"wght"), w);
        }
        Some(t)
    }

    /// How much further from one glyph than its advance the next stands, in em units. For ASCII
    /// characters it is asked for a whole row of pairs at a time.
    #[inline]
    fn pair(&mut self, a: u16, b: u16, ascii: Option<(char, char)>) -> f32 {
        if let (Some(k), Some((x, y))) = (&self.kern, ascii) {
            if let Some(Some(row)) = k.rows.get(x as usize - 32) {
                return row[y as usize - 32];
            }
        }
        self.pair_of(a, b, ascii)
    }

    fn pair_of(&mut self, a: u16, b: u16, ascii: Option<(char, char)>) -> f32 {
        if self.kern.is_none() {
            let plan = self.tables().map(|t| crate::shape::plan(&t, &[b"latn"], &[], true)).unwrap_or_default();
            self.kern = Some(Kern { any: plan.kern || !plan.pos.is_empty(), plan, rows: Vec::new(), pairs: HashMap::default() });
        }
        if !self.kern.as_ref().is_some_and(|k| k.any) {
            return 0.0;
        }
        let row = |face: &Face, kern: &Kern, a: u16, seconds: &[u16]| -> Vec<f32> {
            let Some(t) = face.tables() else { return vec![0.0; seconds.len()] };
            if !kern.plan.kerns(&t, a) {
                return vec![0.0; seconds.len()];
            }
            seconds.iter().map(|&b| kern.plan.pair(&t, a, b) as f32 / face.upm).collect()
        };
        let Some(mut kern) = self.kern.take() else { return 0.0 };
        let by = match ascii {
            Some((x, y)) => {
                let (i, j) = (x as usize - 32, y as usize - 32);
                if kern.rows.is_empty() {
                    kern.rows.resize(95, None);
                }
                if kern.rows[i].is_none() {
                    kern.rows[i] = Some(row(self, &kern, a, &self.ascii_gid[32..127]).into());
                }
                kern.rows[i].as_ref().map_or(0.0, |r| r[j])
            }
            None => match kern.pairs.get(&(a, b)) {
                Some(&by) => by,
                None => {
                    let by = row(self, &kern, a, &[b])[0];
                    kern.pairs.insert((a, b), by);
                    by
                }
            },
        };
        self.kern = Some(kern);
        by
    }
}

struct Kern {
    any: bool,
    plan: Plan,
    /// For each printable ASCII character, how it stands to each other.
    rows: Vec<Option<Box<[f32]>>>,
    pairs: HashMap<(u16, u16), f32>,
}

#[derive(Clone)]
pub struct Glyph {
    pub w: usize,
    pub h: usize,
    pub left: i32,
    pub top: i32,
    pub cov: Vec<u8>,
    /// The pixels of one in colour (0xAARRGGBB), which `cov` then has the shape of.
    pub px: Vec<u32>,
}

/// One glyph of a line of text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    face: u32,
    gid: u16,
    /// How many characters it stands for; none if it belongs to the glyph before it.
    pub chars: u16,
    /// How far the next is from it, and how far from its own place it is drawn, in em units.
    pub adv: f32,
    dx: f32,
    dy: f32,
    /// Its size, of that of the text: small capitals a font does not have are made from large ones.
    size: f32,
    /// An emoji: characters that are one picture.
    whole: bool,
    /// To be slanted, in a face that is not so by itself.
    lean: bool,
    /// A space, of which there is nothing to draw.
    pub space: bool,
}

impl Step {
    fn plain(hit: (u32, u16, f32)) -> Step {
        Step { face: hit.0, gid: hit.1, chars: 1, adv: hit.2, dx: 0.0, dy: 0.0, size: 1.0, whole: false, lean: false, space: false }
    }

    /// How far from its place in the line a glyph is drawn, for text of `px` to the em.
    pub fn moved(&self, px: f32) -> (f32, f32) {
        (self.dx * px, -self.dy * px)
    }
}

/// A glyph in colour in a line of text that is drawn from outlines: where, and how large.
#[derive(Clone, Copy, Debug)]
pub struct Pic {
    step: Step,
    pub at: (f32, f32),
    px: f32,
}

/// What a face makes of text with the features a stack asks for.
struct Shaping {
    /// For words of ASCII alone, and for others: marks are composed only where there are any.
    plain: Plan,
    full: Plan,
    /// What small capitals are made from, in a face that has none.
    small: Option<Small>,
    /// Which ASCII characters of the face `plain` can do something to, once somebody asked.
    starts: std::cell::OnceCell<Box<[bool; 128]>>,
}

/// How many words a stack remembers the glyphs of.
const WORDS: usize = 4096;

/// What a font-family list, weight and slant come down to: the faces to look in, character by
/// character. Layout and paint refer to one of these by its index.
struct Stack {
    families: Vec<String>,
    weight: u16,
    italic: bool,
    /// The faces found so far, each with the characters it is for (none: all).
    faces: Vec<(usize, Option<Rc<[(u32, u32)]>>)>,
    /// What the rules of the page's own faces turn on and off in them.
    own: Vec<(u32, Rc<[crate::look::Feature]>)>,
    /// The page's own faces that had not come when they were looked for.
    awaited: Vec<usize>,
    /// How many of the families have been looked up.
    looked: usize,
    /// The first face with a space: its metrics are the line's.
    primary: usize,
    ascii: [(u32, u16, f32); 128],
    /// Where other characters were found: face, glyph and advance in em units, and whether a word with
    /// it has to go through the tables of the font.
    other: HashMap<char, ((u32, u16, f32), bool)>,
    look: Rc<Look>,
    /// The letters are set apart: none of them join.
    spaced: bool,
    kern: bool,
    /// Which ASCII characters are of that kind, once that is known, and whether any is.
    joins: Option<Box<[bool; 128]>>,
    joined: bool,
    shaping: HashMap<(u32, u8), Rc<Shaping>>,
    words: HashMap<Box<str>, Rc<[Step]>>,
    /// How wide words are, in em units, and how many glyphs they have that room is put after: of those
    /// that take more than adding up.
    sums: HashMap<Box<str>, (f32, usize)>,
}

struct WebFace {
    rule: FontRule,
    /// Where its data came from, once it is loaded.
    loaded: Option<Loaded>,
    failed: bool,
    /// Since when it is on its way, if the page goes on in the meantime.
    since: Option<Instant>,
    /// It has come, but after its time.
    late: bool,
}

impl WebFace {
    /// Is text that is to be in it not shown yet?
    fn veils(&self) -> bool {
        self.waiting().is_some_and(|t| t.elapsed() < self.rule.display.periods().0)
    }

    fn waiting(&self) -> Option<Instant> {
        self.since.filter(|_| self.loaded.is_none() && !self.failed)
    }
}

#[derive(Clone)]
enum Loaded {
    Data(String),
    Face(usize),
}

pub struct Fonts {
    faces: Vec<Option<Face>>,
    stacks: Vec<Stack>,
    by_stack: HashMap<(Vec<String>, u16, bool, Rc<Look>, bool), usize>,
    plain: Rc<Look>,
    /// Room for the glyphs of a line, lent to whoever draws one.
    pub line: Vec<Step>,
    by_key: HashMap<(String, bool, bool), Option<usize>>,
    by_path: HashMap<(PathBuf, u32), usize>,
    db: Option<fontdb::Database>,
    /// By face, glyph and whether it is slanted, and by size and the colour of the text if that shows in it.
    glyphs: HashMap<(u64, u64), Glyph>,
    /// The glyphs in colour that have some of the colour of the text in them.
    tinted: crate::map::HashSet<(u32, u16)>,
    /// The font the system has for emoji, once one was needed.
    emoji: Option<Option<usize>>,
    fallback: Option<usize>,
    /// What was worked out for a face, a script, a look and whether letters are apart: a font may have
    /// many rules, and most pages want the same of it.
    shapings: HashMap<(u32, u8, Rc<Look>, bool), Rc<Shaping>>,
    web: Vec<WebFace>,
    /// How many fonts scripts have given as bytes.
    pub given: usize,
    /// Faces that scripts have added to the page's.
    pub added: Vec<FontRule>,
    /// Does layout wait for the fonts of a page? It does where the page is drawn once or its result is
    /// to be the same from run to run; in a window text shows first, as `font-display` has it.
    pub patient: bool,
    pub coming: Coming,
    /// How many faces had text waiting for them unseen, when that was last looked at.
    veiled: usize,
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

/// Where the systems keep the font they have for emoji.
#[cfg(windows)]
const EMOJI: &[&str] = &["seguiemj.ttf"];
#[cfg(target_os = "macos")]
const EMOJI: &[&str] = &["Apple Color Emoji.ttc"];
#[cfg(not(any(windows, target_os = "macos")))]
const EMOJI: &[&str] = &["truetype/noto/NotoColorEmoji.ttf", "noto/NotoColorEmoji.ttf", "google-noto-color-emoji-fonts/NotoColorEmoji.ttf", "noto-emoji/NotoColorEmoji.ttf", "truetype/NotoColorEmoji.ttf"];

/// The script a character is of, by which a font picks its features; none for those that go with any.
fn script(c: char) -> Option<u8> {
    Some(match c as u32 {
        0x41..=0x5A | 0x61..=0x7A | 0xAA | 0xBA | 0xC0..=0xD6 | 0xD8..=0xF6 | 0xF8..=0x2AF | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xFB00..=0xFB06 => LATIN,
        0x370..=0x3FF | 0x1F00..=0x1FFF => 1,
        0x400..=0x52F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => 2,
        0..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x2000..=0x2BFF => return None,
        // Those of private use are of whatever kind the font made them.
        0xE000..=0xF8FF | 0xF0000.. => return None,
        0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x1B000..=0x1B16F | 0x20000..=0x3FFFF => EASTERN,
        _ => OTHER,
    })
}
const LATIN: u8 = 0;
const EASTERN: u8 = 3;
/// Emoji, and scripts whose shapes are not worked out here.
const OTHER: u8 = 4;
const SCRIPTS: [&[&[u8; 4]]; 5] = [&[b"latn"], &[b"grek"], &[b"cyrl"], &[b"hani", b"kana", b"hang"], &[]];

/// Is a run of characters that can be an emoji to be shown as one, and is it because it was asked for?
fn shown(seq: &[char], look: Option<bool>, by_kind: bool) -> Option<bool> {
    use crate::emoji::{able, picture, AS_PICTURE, AS_TEXT};
    let first = *seq.first()?;
    match seq.get(1) {
        Some(&AS_PICTURE) => return Some(true),
        Some(&AS_TEXT) => return None,
        _ => {}
    }
    match look {
        Some(true) => Some(true),
        Some(false) => None,
        None if picture(first) => Some(by_kind),
        None => (seq.len() > 1 && able(first)).then_some(true),
    }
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
    ("segoe ui symbol", ["seguisym.ttf"; 4]),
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

impl Stack {
    fn new(families: Vec<String>, weight: u16, italic: bool) -> Stack {
        Stack {
            families,
            weight,
            italic,
            faces: Vec::new(),
            own: Vec::new(),
            awaited: Vec::new(),
            looked: 0,
            primary: usize::MAX,
            ascii: [(u32::MAX, 0, 0.0); 128],
            other: HashMap::default(),
            look: Rc::default(),
            spaced: false,
            kern: true,
            joins: None,
            joined: false,
            shaping: HashMap::default(),
            words: HashMap::default(),
            sums: HashMap::default(),
        }
    }
}

impl Fonts {
    pub fn new() -> Fonts {
        Fonts {
            faces: Vec::new(),
            stacks: Vec::new(),
            by_stack: HashMap::default(),
            plain: Rc::default(),
            line: Vec::new(),
            by_key: HashMap::default(),
            by_path: HashMap::default(),
            db: None,
            glyphs: HashMap::default(),
            tinted: Default::default(),
            emoji: None,
            fallback: None,
            shapings: HashMap::default(),
            web: Vec::new(),
            given: 0,
            added: Vec::new(),
            patient: true,
            coming: Coming::default(),
            veiled: 0,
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
        let mut face = Face {
            ascent: font.ascent_unscaled() / upm,
            descent: -font.descent_unscaled() / upm,
            line_gap: font.line_gap_unscaled() / upm,
            upm,
            font,
            ascii_adv,
            ascii_gid,
            index,
            wght: weight.map(f32::from),
            colour: false,
            kern: None,
            bold,
            slant,
        };
        face.colour = face.tables().is_some_and(|t| crate::colour::any(&t));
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
        // The font of the system for emoji, by its name.
        let own = if cfg!(windows) { "segoe ui emoji" } else if cfg!(target_os = "macos") { "apple color emoji" } else { "noto color emoji" };
        if fam == own {
            return self.system_emoji();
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
            self.glyphs.retain(|k, _| !gone.contains(&((k.0 >> 32) as usize)));
            self.tinted.retain(|k| !gone.contains(&(k.0 as usize)));
            self.shapings.retain(|k, _| !gone.contains(&(k.0 as usize)));
            for i in gone {
                self.faces[i] = None;
            }
        }
        self.web.clear();
        self.added.clear();
        // What is still on its way comes back to nobody.
        self.coming = Coming::default();
        self.veiled = 0;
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
                None => WebFace { rule, loaded: None, failed: false, since: None, late: false },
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
        // One that comes too late is not used: the page has been read without it by now.
        let w = &self.web[i];
        let late = w.waiting().zip(w.rule.display.periods().1).is_some_and(|(t, most)| t.elapsed() > most);
        let url = url.filter(|_| !late);
        self.web[i].late = late;
        self.web[i].failed = url.is_none();
        self.web[i].loaded = url.map(Loaded::Data);
        self.by_stack.clear();
    }

    /// A face is on its way from now on.
    pub fn await_web(&mut self, i: usize) {
        self.web[i].since.get_or_insert_with(Instant::now);
        self.veiled = self.web.iter().filter(|w| w.veils()).count();
    }

    /// Is the text of a stack not to be seen yet, because the font it is to be in may still come?
    pub fn hidden(&self, stack: usize) -> bool {
        // The families before the first that is there are awaited.
        self.veiled > 0 && self.stacks[stack].awaited.iter().filter_map(|&i| self.web.get(i)).any(WebFace::veils)
    }

    /// See again which text waits unseen. Answers whether some is to be seen from now on.
    pub fn unveil(&mut self) -> bool {
        let now = self.web.iter().filter(|w| w.veils()).count();
        std::mem::replace(&mut self.veiled, now) > now
    }

    /// How long until something changes for text whose fonts are on their way.
    pub fn next_change(&self) -> Option<Duration> {
        (!self.coming.out.is_empty()).then_some(Duration::from_millis(25))
    }

    /// Which of the page's faces, by number, text in these families is set in.
    pub fn web_for(&self, families: &[String], weight: u16, italic: bool, text: &str) -> Vec<usize> {
        let of = |i: &usize| {
            let ranges = &self.web[*i].rule.ranges;
            ranges.is_empty() || ranges.iter().any(|&(a, b)| text.chars().any(|c| (a..=b).contains(&(c as u32))))
        };
        families.iter().flat_map(|f| self.web_matches(f, weight, italic)).filter(of).collect()
    }

    /// Put a face behind the page's own for as long as it takes to see to it; answers its number.
    pub fn lend(&mut self, rule: FontRule) -> usize {
        self.web.push(WebFace { rule, loaded: None, failed: false, since: None, late: false });
        self.web.len() - 1
    }
    /// Take it away again, and say how far it got.
    pub fn give_back(&mut self) -> Stage {
        let stage = self.stages().pop().map_or(Stage::Failed, |s| s.1);
        self.web.pop();
        self.veiled = self.web.iter().filter(|w| w.veils()).count();
        stage
    }

    /// How far each of the page's faces has got.
    pub fn stages(&self) -> Vec<(FontRule, Stage)> {
        let stage = |w: &WebFace| match (&w.loaded, w.failed, w.since) {
            _ if w.late => Stage::Loaded,
            (Some(_), ..) => Stage::Loaded,
            (_, true, _) => Stage::Failed,
            (.., Some(_)) => Stage::Loading,
            _ => Stage::Unloaded,
        };
        self.web.iter().map(|w| (w.rule.clone(), stage(w))).collect()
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
        self.resolve_as(families, weight, italic, &self.plain.clone(), false)
    }

    /// The same, for text that wants certain of the shapes a font has. `spaced`: its letters are set apart.
    pub fn resolve_as(&mut self, families: &[String], weight: u16, italic: bool, look: &Rc<Look>, spaced: bool) -> usize {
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
        let key = (families.to_vec(), weight, italic, look.clone(), spaced);
        if let Some(&i) = self.by_stack.get(&key) {
            return i;
        }
        let kern = look.settings.iter().find(|f| &f.0 == b"kern").map_or(look.kerning(), |f| f.1 > 0);
        let mut stack = Stack { look: look.clone(), spaced, kern, ..Stack::new(families.to_vec(), weight, italic) };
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
                if !self.web[i].rule.features.is_empty() {
                    stack.own.push((f as u32, self.web[i].rule.features.clone()));
                }
            } else if !self.web[i].failed {
                stack.awaited.push(i);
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
        self.find_other(stack, ch).0
    }

    fn find_other(&mut self, stack: usize, ch: char) -> ((u32, u16, f32), bool) {
        if let Some(&hit) = self.stacks[stack].other.get(&ch) {
            return hit;
        }
        let hit = self.find_slow(stack, ch);
        let joins = crate::emoji::joins(ch) || crate::emoji::picture(ch) || (self.stacks[stack].look.sorts() && crate::emoji::able(ch)) || {
            // The features that are on without being asked for matter to few scripts.
            let of = script(ch).unwrap_or(LATIN);
            hit.1 != 0 && (of < EASTERN || (of == EASTERN && *self.stacks[stack].look != *self.plain)) && {
                let sh = self.shaping(stack, hit.0, of);
                sh.small.is_some_and(|s| (s.lower && ch.is_lowercase()) || (s.upper && ch.is_uppercase())) || self.faces[hit.0 as usize].as_ref().and_then(|f| f.tables()).is_some_and(|t| sh.full.starts(&t, hit.1))
            }
        };
        self.stacks[stack].other.insert(ch, (hit, joins));
        (hit, joins)
    }

    /// The features at work in a face, for a script.
    fn shaping(&mut self, stack: usize, face: u32, of: u8) -> Rc<Shaping> {
        let st = &self.stacks[stack];
        if let Some(s) = st.shaping.get(&(face, of)) {
            return s.clone();
        }
        // What the rule of a web font says is for this page only.
        let known = st.own.is_empty().then(|| (face, of, st.look.clone(), st.spaced));
        if let Some(s) = known.as_ref().and_then(|k| self.shapings.get(k)).cloned() {
            self.stacks[stack].shaping.insert((face, of), s.clone());
            return s;
        }
        let mut sh = Shaping { plain: Plan::default(), full: Plan::default(), small: None, starts: Default::default() };
        if let Some(t) = self.faces[face as usize].as_ref().and_then(|f| f.tables()) {
            let mut wanted = st.look.features(st.spaced, st.own.iter().find(|o| o.0 == face).map_or(&[], |o| &o.1));
            if let Some((tags, small)) = st.look.small() {
                let has = |tags: &[&[u8; 4]]| crate::shape::has(&t, SCRIPTS[of as usize], tags);
                // Petite capitals may be small ones, and small ones may be large ones made smaller.
                if !has(tags) {
                    let near: &[&[u8; 4]] = match (small.lower, small.upper) {
                        (true, true) => &[b"smcp", b"c2sc"],
                        (true, false) => &[b"smcp"],
                        _ => &[b"c2sc"],
                    };
                    if has(near) {
                        wanted.extend(near.iter().map(|t| (**t, 1)));
                    } else {
                        sh.small = Some(small);
                    }
                }
            }
            sh.full = crate::shape::plan(&t, SCRIPTS[of as usize], &wanted, st.kern);
            if of == OTHER && self.faces[face as usize].as_ref().is_some_and(|f| f.colour) {
                // The people of a family may be marks on each other.
                wanted.extend([(*b"mark", 1), (*b"mkmk", 1)]);
                sh.full = crate::shape::plan(&t, SCRIPTS[of as usize], &wanted, st.kern);
            }
            wanted.extend([b"ccmp", b"locl", b"rlig", b"rclt"].iter().filter(|t| !st.look.settings.iter().any(|f| f.0 == ***t)).map(|t| (**t, 0)));
            sh.plain = crate::shape::plan(&t, SCRIPTS[of as usize], &wanted, st.kern);
        }
        let sh = Rc::new(sh);
        if self.shapings.len() > 1000 {
            self.shapings.clear();
        }
        if let Some(k) = known {
            self.shapings.insert(k, sh.clone());
        }
        self.stacks[stack].shaping.insert((face, of), sh.clone());
        sh
    }

    /// Find out which ASCII characters a word has to go through the tables of the font for.
    fn ready(&mut self, stack: usize) {
        if self.stacks[stack].joins.is_some() {
            return;
        }
        let ascii = self.stacks[stack].ascii;
        let mut joins = Box::new([false; 128]);
        let mut faces: Vec<u32> = ascii[32..127].iter().map(|h| h.0).collect();
        faces.sort_unstable();
        faces.dedup();
        for f in faces {
            let sh = self.shaping(stack, f, LATIN);
            if sh.plain.sub.is_empty() && !sh.plain.morx && sh.plain.pos.is_empty() && sh.small.is_none() {
                continue;
            }
            let Some(face) = self.faces[f as usize].as_ref() else { continue };
            let starts = sh.starts.get_or_init(|| {
                let t = face.tables();
                Box::new(std::array::from_fn(|c| face.ascii_gid[c] != 0 && t.as_ref().is_some_and(|t| sh.plain.starts(t, face.ascii_gid[c]))))
            });
            for c in 33u8..127 {
                let small = sh.small.is_some_and(|s| (s.lower && c.is_ascii_lowercase()) || (s.upper && c.is_ascii_uppercase()));
                joins[c as usize] |= ascii[c as usize].0 == f && ascii[c as usize].1 != 0 && (small || starts[c as usize]);
            }
        }
        self.stacks[stack].joined = joins.iter().any(|j| *j);
        self.stacks[stack].joins = Some(joins);
    }

    /// The font the system has for emoji. It is large, and not read before there is one to show.
    fn system_emoji(&mut self) -> Option<usize> {
        if let Some(known) = self.emoji {
            return known;
        }
        let mut found = EMOJI.iter().find_map(|name| self.load_path(font_dir().join(name), 0));
        if found.is_none() {
            let db = self.db.get_or_insert_with(|| {
                let mut db = fontdb::Database::new();
                db.load_system_fonts();
                db
            });
            let source = db.faces().find(|f| f.families.iter().any(|n| n.0.to_ascii_lowercase().contains("color emoji"))).map(|f| (f.source.clone(), f.index));
            if let Some((fontdb::Source::File(p), index)) = source {
                found = self.load_path(p, index);
            }
        }
        self.emoji = Some(found);
        found
    }

    /// The face for an emoji. The page's own fonts come first; where a picture was asked for, only
    /// if it is one in colour that they have.
    fn picture_face(&mut self, stack: usize, c: char, asked: bool) -> Option<u32> {
        let mut seen = 0;
        loop {
            while let Some((f, ranges)) = self.stacks[stack].faces.get(seen) {
                seen += 1;
                if !in_ranges(ranges, c as u32) {
                    continue;
                }
                if let Some(hit) = self.glyph_in(*f, c) {
                    let face = self.faces[*f].as_ref();
                    if !asked || face.is_some_and(|f| f.colour && f.tables().is_some_and(|t| crate::colour::has(&t, hit.1))) {
                        return Some(hit.0);
                    }
                }
            }
            if !self.look_on(stack) {
                break;
            }
        }
        let f = self.system_emoji()?;
        self.glyph_in(f, c).map(|h| h.0)
    }

    /// The first face that has all the characters of a sign that is to show as text, and not in colour.
    fn text_face(&mut self, stack: usize, chars: &[char]) -> Option<u32> {
        let has = |fonts: &mut Fonts, f: usize| {
            let hits: Option<Vec<u16>> = chars.iter().filter(|c| !invisible(**c)).map(|&c| fonts.glyph_in(f, c).map(|h| h.1)).collect();
            let face = fonts.faces[f].as_ref()?;
            (hits.is_some() && !(face.colour && face.tables().is_some_and(|t| hits.iter().flatten().any(|&g| crate::colour::has(&t, g))))).then_some(f as u32)
        };
        let mut seen = 0;
        loop {
            while let Some((f, ranges)) = self.stacks[stack].faces.get(seen) {
                seen += 1;
                let (f, inside) = (*f, in_ranges(ranges, chars[0] as u32));
                if let Some(f) = inside.then(|| has(self, f)).flatten() {
                    return Some(f);
                }
            }
            if !self.look_on(stack) {
                break;
            }
        }
        FALLBACK.iter().find_map(|(name, index)| self.load_path(font_dir().join(name), *index).and_then(|f| has(self, f)))
    }

    /// Add the faces of the next family of a stack.
    fn look_on(&mut self, stack: usize) -> bool {
        let mut s = std::mem::replace(&mut self.stacks[stack], Stack::new(Vec::new(), 400, false));
        let more = self.look_further(&mut s);
        self.stacks[stack] = s;
        more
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
            if !self.look_on(stack) {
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

    /// The glyphs of a line of text, one after another.
    fn walk(&mut self, stack: usize, text: &str, mut out: impl FnMut(Step)) {
        self.ready(stack);
        let quick = !self.stacks[stack].joined && text.is_ascii();
        let kern = self.stacks[stack].kern;
        // The one before, which waits to be told how close the next stands to it.
        let mut last: Option<(Step, char)> = None;
        let mut rest = text;
        while !rest.is_empty() {
            let word = if quick {
                rest
            } else {
                match rest.find([' ', '\u{A0}']) {
                    Some(0) => &rest[..if rest.as_bytes()[0] == b' ' { 1 } else { 2 }],
                    Some(i) => &rest[..i],
                    None => rest,
                }
            };
            rest = &rest[word.len()..];
            if !quick && self.word_joins(stack, word) {
                for (word, run) in self.runs(stack, word) {
                    let first = word.chars().next().unwrap_or(' ');
                    for (i, s) in run.iter().enumerate() {
                        if let Some((mut l, c)) = last.take() {
                            if i == 0 && kern {
                                l.adv += self.close(&l, s, c, first, false);
                            }
                            out(l);
                        }
                        last = Some((*s, ' '));
                    }
                    if let Some(l) = &mut last {
                        l.1 = word.chars().next_back().unwrap_or(' ');
                    }
                }
                continue;
            }
            for c in word.chars() {
                let s = Step { space: matches!(c, ' ' | '\u{A0}'), ..Step::plain(self.find(stack, c)) };
                if let Some((mut l, before)) = last {
                    if kern {
                        l.adv += self.close(&l, &s, before, c, true);
                    }
                    out(l);
                }
                last = Some((s, c));
            }
        }
        if let Some((l, _)) = last {
            out(l);
        }
    }

    /// How much closer or further than they would a glyph and the next stand. `plain`: they are the
    /// ones their characters have of themselves.
    #[inline]
    fn close(&mut self, l: &Step, s: &Step, a: char, b: char, plain: bool) -> f32 {
        if l.face != s.face || l.gid == 0 || s.gid == 0 || l.whole || s.whole {
            return 0.0;
        }
        let Some(f) = self.faces[l.face as usize].as_mut() else { return 0.0 };
        if f.kern.as_ref().is_some_and(|k| !k.any) {
            return 0.0;
        }
        let ascii = |c: char| (' '..='~').contains(&c);
        if plain && ascii(a) && ascii(b) {
            return f.pair(l.gid, s.gid, Some((a, b)));
        }
        let of = |c: char| script(c).is_none_or(|s| s < EASTERN);
        if of(a) && of(b) { f.pair(l.gid, s.gid, None) * l.size } else { 0.0 }
    }

    fn word_joins(&mut self, stack: usize, word: &str) -> bool {
        word.chars().any(|c| match &self.stacks[stack].joins {
            Some(j) if (c as usize) < 128 => j[c as usize],
            _ => c != '\u{A0}' && self.find_other(stack, c).1,
        })
    }

    /// The glyphs of a word that has to go through the tables; of a very long one, in parts.
    fn runs<'t>(&mut self, stack: usize, word: &'t str) -> Vec<(&'t str, Rc<[Step]>)> {
        const PART: usize = 200;
        let mut out = Vec::new();
        let mut rest = word;
        while !rest.is_empty() {
            let cut = rest.char_indices().enumerate().find(|(n, (_, c))| *n >= PART && !crate::emoji::joins(*c) || *n >= PART * 2).map_or(rest.len(), |(_, (i, _))| i);
            let part = &rest[..cut];
            rest = &rest[cut..];
            let run = match self.stacks[stack].words.get(part) {
                Some(r) => r.clone(),
                None => {
                    let r: Rc<[Step]> = self.run(stack, part).into();
                    let words = &mut self.stacks[stack].words;
                    if words.len() >= WORDS {
                        words.clear();
                    }
                    words.insert(part.into(), r.clone());
                    r
                }
            };
            out.push((part, run));
        }
        out
    }

    fn run(&mut self, stack: usize, word: &str) -> Vec<Step> {
        use crate::emoji::{sequence, AS_PICTURE, AS_TEXT};
        let chars: Vec<char> = word.chars().collect();
        let ascii = word.is_ascii();
        let (look, by_kind) = (self.stacks[stack].look.emoji(), self.stacks[stack].look.by_kind());
        let sorts = self.stacks[stack].look.sorts();
        let mut out: Vec<Step> = Vec::new();
        let mut at = 0;
        while at < chars.len() {
            let n = sequence(chars[at..].iter().copied());
            if let Some(asked) = shown(&chars[at..at + n], look, by_kind) {
                if let Some(f) = self.picture_face(stack, chars[at], asked) {
                    self.picture(stack, f, &chars[at..at + n], &mut out);
                    at += n;
                    continue;
                }
            } else if chars[at..at + n].iter().any(|c| matches!(*c, AS_TEXT | '\u{20E3}')) || (sorts && !chars[at].is_ascii() && crate::emoji::able(chars[at])) {
                if let Some(f) = self.text_face(stack, &chars[at..at + n]) {
                    self.picture(stack, f, &chars[at..at + n], &mut out);
                    at += n;
                    continue;
                }
            }
            if let (AS_TEXT | AS_PICTURE, Some(head)) = (chars[at], out.iter_mut().rev().find(|s| s.chars > 0)) {
                head.chars += 1;
                at += 1;
                continue;
            }
            let hit = self.find(stack, chars[at]);
            if hit.1 == 0 {
                out.push(Step::plain(hit));
                at += 1;
                continue;
            }
            // As many as are of the same face and script.
            let mut of = script(chars[at]);
            let mut end = at + 1;
            while end < chars.len() {
                let c = chars[end];
                let next = self.find(stack, c);
                let s = script(c);
                if next.0 != hit.0 || next.1 == 0 || (s.is_some() && of.is_some() && s != of) || shown(&chars[end..end + sequence(chars[end..].iter().copied())], look, by_kind).is_some() {
                    break;
                }
                of = of.or(s);
                end += 1;
            }
            self.letters(stack, hit.0, of.unwrap_or(LATIN), &chars[at..end], ascii, &mut out);
            at = end;
        }
        out
    }

    /// The glyphs of letters that are of one face and script.
    fn letters(&mut self, stack: usize, face: u32, of: u8, chars: &[char], ascii: bool, out: &mut Vec<Step>) {
        let sh = self.shaping(stack, face, of);
        let mut items = Vec::new();
        // Which of the characters are made smaller.
        let mut small = vec![false; chars.len()];
        for (i, &c) in chars.iter().enumerate() {
            let mut put = |gid: u16| items.push(Item { gid, from: i as u16, dx: 0, dy: 0, more: 0 });
            if let Some(s) = sh.small {
                if s.lower && c.is_lowercase() {
                    let large: Vec<u16> = c.to_uppercase().filter_map(|u| self.glyph_in(face as usize, u)).map(|h| h.1).collect();
                    if !large.is_empty() {
                        large.into_iter().for_each(&mut put);
                        small[i] = true;
                        continue;
                    }
                }
                small[i] = s.upper && c.is_uppercase();
            }
            put(self.find(stack, c).1);
        }
        let Some(f) = self.faces[face as usize].as_ref() else { return };
        if let Some(t) = f.tables() {
            if ascii { &sh.plain } else { &sh.full }.run(&t, &mut items);
        }
        self.settle(face, &items, chars.len(), &small, false, false, out);
    }

    /// The glyphs of characters that are one emoji.
    fn picture(&mut self, stack: usize, face: u32, chars: &[char], out: &mut Vec<Step>) {
        let sh = self.shaping(stack, face, OTHER);
        let italic = self.stacks[stack].italic;
        let Some(f) = self.faces[face as usize].as_ref() else { return };
        let steers = |c: char| invisible(c) || ('\u{E0020}'..='\u{E007F}').contains(&c);
        let glyphs = |chosen: bool| {
            let mut items: Vec<Item> = Vec::new();
            for (i, &c) in chars.iter().enumerate().filter(|(_, c)| chosen || **c != crate::emoji::AS_PICTURE) {
                let gid = f.font.glyph_id(c).0;
                if gid != 0 || !steers(c) {
                    items.push(Item { gid, from: i as u16, dx: 0, dy: 0, more: 0 });
                }
            }
            let before = items.clone();
            if let Some(t) = f.tables() {
                sh.full.run(&t, &mut items);
            }
            // What only joins or steers, and is left, is not drawn.
            items.retain(|i| !(before.contains(&Item { dx: 0, dy: 0, more: 0, ..*i }) && steers(chars[i.from as usize])));
            items
        };
        // Some fonts have the sign that asks for a picture in their rules, and some take it for granted.
        let mut items = glyphs(true);
        if items.len() > 1 && chars.contains(&crate::emoji::AS_PICTURE) {
            let without = glyphs(false);
            if without.len() < items.len() {
                items = without;
            }
        }
        items.iter_mut().for_each(|i| i.from = 0);
        self.settle(face, &items, chars.len(), &[false], true, italic && !f.slant, out);
    }

    /// Turn the glyphs a face gave for `n` characters into steps.
    #[allow(clippy::too_many_arguments)]
    fn settle(&self, face: u32, items: &[Item], n: usize, small: &[bool], whole: bool, lean: bool, out: &mut Vec<Step>) {
        let Some(f) = self.faces[face as usize].as_ref() else { return };
        if items.is_empty() {
            return out.push(Step { chars: n as u16, whole, ..Step::plain((face, 0, 0.0)) });
        }
        let mut at = 0;
        while at < items.len() {
            // Glyphs that came from the same characters stay together, with those of characters that have none.
            let from = items[at].from;
            let end = items[at..].iter().position(|i| i.from != from).map_or(items.len(), |k| at + k);
            let until = items.get(end).map_or(n, |i| i.from as usize);
            let start = if at == 0 { 0 } else { from as usize };
            for (k, i) in items[at..end].iter().enumerate() {
                let size = if small.get(from as usize) == Some(&true) { 0.7 } else { 1.0 };
                out.push(Step {
                    face,
                    gid: i.gid,
                    chars: if k == 0 { until.saturating_sub(start) as u16 } else { 0 },
                    adv: (f.font.h_advance_unscaled(GlyphId(i.gid)) + i.more as f32) / f.upm * size,
                    dx: i.dx as f32 / f.upm * size,
                    dy: i.dy as f32 / f.upm * size,
                    size,
                    whole,
                    lean,
                    space: false,
                });
            }
            at = end;
        }
    }

    /// The glyphs of a line of text, put in `out`.
    pub fn steps(&mut self, stack: usize, text: &str, out: &mut Vec<Step>) {
        out.clear();
        self.walk(stack, text, |s| out.push(s));
    }

    pub fn measure(&mut self, stack: usize, px: f32, text: &str) -> f32 {
        let mut w = 0.0;
        self.walk(stack, text, |s| w += s.adv);
        w * px
    }

    /// How wide a word of ASCII is, in em units, if all there is to know for that is known already.
    fn quick(&self, stack: usize, text: &str) -> Option<f32> {
        let st = &self.stacks[stack];
        let joins = st.joins.as_ref()?;
        let (mut w, mut at) = (0.0, u32::MAX);
        let mut rows: &[Option<Box<[f32]>>] = &[];
        // The advance of the character before and which it is; that of a missing one is not kerned.
        let mut last = (0.0, 0);
        for &b in text.as_bytes() {
            if !(32..127).contains(&b) || joins[b as usize] {
                return None;
            }
            let (face, gid, adv) = st.ascii[b as usize];
            if face != at {
                at = face;
                last.1 = 0;
                rows = &[];
                if st.kern {
                    let k = self.faces[face as usize].as_ref()?.kern.as_ref()?;
                    rows = if k.any { &k.rows[..] } else { &[] };
                    if k.any && rows.is_empty() {
                        return None;
                    }
                }
            }
            if last.1 != 0 && gid != 0 && !rows.is_empty() {
                last.0 += rows[last.1 as usize - 32].as_ref()?[b as usize - 32];
            }
            w += last.0;
            last = (adv, if gid != 0 { b } else { 0 });
        }
        Some(w + last.0)
    }

    /// How wide a line of text is whose letters are set apart by `spacing`.
    pub fn width(&mut self, stack: usize, px: f32, spacing: f32, text: &str) -> f32 {
        if let Some(w) = self.quick(stack, text) {
            return w * px + spacing * text.len() as f32;
        }
        let (mut w, mut n) = (0.0, 0);
        let word = !text.contains(' ');
        if let Some(&(w, n)) = self.stacks[stack].sums.get(text).filter(|_| word) {
            return w * px + spacing * n as f32;
        }
        self.walk(stack, text, |s| {
            w += s.adv;
            n += (s.chars > 0) as usize;
        });
        if word {
            let sums = &mut self.stacks[stack].sums;
            if sums.len() >= WORDS {
                sums.clear();
            }
            sums.insert(text.into(), (w, n));
        }
        w * px + spacing * n as f32
    }

    /// How wide each character of a line of text is. All of an emoji is where its first character is;
    /// letters that are joined share what they have.
    pub fn widths(&mut self, stack: usize, px: f32, spacing: f32, text: &str) -> Vec<f32> {
        let mut parts: Vec<(usize, f32, bool)> = Vec::new();
        self.walk(stack, text, |s| match parts.last_mut() {
            Some(p) if s.chars == 0 => p.1 += s.adv,
            _ => parts.push((s.chars as usize, s.adv, s.whole)),
        });
        let mut out = Vec::with_capacity(text.len());
        for (n, adv, whole) in parts {
            let w = adv * px + spacing;
            out.extend((0..n).map(|i| if !whole { w / n as f32 } else if i == 0 { w } else { 0.0 }));
        }
        out
    }

    /// How much closer the first letter of a text stands to what is written before it.
    pub fn joint(&mut self, stack: usize, px: f32, before: char, first: char) -> f32 {
        let st = &self.stacks[stack];
        if !st.kern {
            return 0.0;
        }
        if let (' '..='~', ' '..='~') = (before, first) {
            let (a, b) = (st.ascii[before as usize], st.ascii[first as usize]);
            if a.0 != b.0 || a.1 == 0 || b.1 == 0 {
                return 0.0;
            }
            return self.faces[a.0 as usize].as_mut().map_or(0.0, |f| f.pair(a.1, b.1, Some((before, first)))) * px;
        }
        let (a, b) = (Step::plain(self.find(stack, before)), Step::plain(self.find(stack, first)));
        self.close(&a, &b, before, first, true) * px
    }

    /// The outlines of a line of text whose baseline starts at (x, y), added to `out`, and its glyphs in
    /// colour, added to `pics`; answers how wide it is. `scale` is how many pixels a unit is drawn at.
    #[allow(clippy::too_many_arguments)]
    pub fn shape(&mut self, stack: usize, px: f32, text: &str, at: (f32, f32), spacing: f32, scale: f32, out: &mut Vec<(Vec<(f32, f32)>, bool)>, pics: &mut Vec<Pic>) -> f32 {
        use ab_glyph::OutlineCurve::*;
        let mut steps = Vec::new();
        self.steps(stack, text, &mut steps);
        let mut pen = at.0;
        for (i, s) in steps.iter().enumerate() {
            let face = self.faces[s.face as usize].as_ref().filter(|_| s.adv != 0.0 || s.gid != 0);
            let (px, whole) = (px * s.size, px);
            let (x, y) = (pen + s.dx * whole, at.1 - s.dy * whole);
            if face.is_some_and(|f| f.colour && f.tables().is_some_and(|t| crate::colour::has(&t, s.gid))) {
                pics.push(Pic { step: *s, at: (x, y), px });
            } else if let Some((f, o)) = face.and_then(|f| Some((f, f.font.outline(GlyphId(s.gid))?))) {
                let k = px / f.upm;
                let lean = if f.slant || s.lean { 0.25 } else { 0.0 };
                let to = |p: ab_glyph::Point| (x + (p.x + p.y * lean) * k, y - p.y * k);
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
            // The space between letters comes after all that belongs to one.
            pen += s.adv * whole + if steps.get(i + 1).is_none_or(|n| n.chars > 0) { spacing } else { 0.0 };
        }
        pen - at.0
    }

    /// A glyph in colour as a picture, `scale` pixels to the unit, with what leads from its pixels to
    /// where it is in the text.
    pub fn pic(&mut self, p: &Pic, scale: f32, ink: Color) -> Option<(Rc<crate::layout::Image>, crate::vector::Mat)> {
        use crate::vector::Mat;
        // No larger than can be of use.
        let scale = scale.min(2048.0 / p.px.max(1e-3)).max(1e-3);
        let g = self.glyph_of(&p.step, p.px / p.step.size * scale, ink);
        if g.w == 0 || g.h == 0 || g.px.is_empty() {
            return None;
        }
        let rgba = g.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect();
        let m = Mat::shift(p.at.0, p.at.1).then(&Mat::stretch(1.0 / scale, 1.0 / scale)).then(&Mat::shift(g.left as f32, g.top as f32));
        Some((Rc::new(crate::layout::Image::new(g.w as u32, g.h as u32, rgba)), m))
    }

    /// Rasterise (or fetch from cache) the glyph for `ch` at `px` em size.
    #[cfg(test)]
    pub fn glyph(&mut self, stack: usize, px: f32, ch: char) -> &Glyph {
        let s = Step::plain(self.find(stack, ch));
        self.glyph_of(&s, px, Color::BLACK)
    }

    /// Rasterise (or fetch from cache) a glyph of text of `px` to the em, which is written in `ink`.
    pub fn glyph_of(&mut self, s: &Step, px: f32, ink: Color) -> &Glyph {
        let (face, gid, px) = (s.face, s.gid, px * s.size);
        let rgb = (ink.r as u32) << 16 | (ink.g as u32) << 8 | ink.b as u32 | 0xFF00_0000;
        let tint = if !self.tinted.is_empty() && self.tinted.contains(&(face, gid)) { rgb } else { 0 };
        let key = ((face as u64) << 32 | (gid as u64) << 1 | s.lean as u64, (px.to_bits() as u64) << 32 | tint as u64);
        let (faces, tinted) = (&self.faces, &mut self.tinted);
        self.glyphs.entry(key).or_insert_with(|| {
            let blank = s.adv == 0.0 && gid == 0;
            let f = faces[face as usize].as_ref().filter(|_| !blank);
            let pic = f.filter(|f| f.colour).and_then(|f| in_colour(f, gid, px, Color { a: 255, ..ink }, f.slant || s.lean));
            match (pic, f) {
                (Some((g, mixed)), _) => {
                    // From now on it is looked for by the colour of the text too, and not found here.
                    if mixed {
                        tinted.insert((face, gid));
                    }
                    g
                }
                (None, Some(f)) => outlined(f, gid, px, s.lean),
                _ => Glyph::empty(),
            }
        })
    }
}

impl Glyph {
    fn empty() -> Glyph {
        Glyph { w: 0, h: 0, left: 0, top: 0, cov: Vec::new(), px: Vec::new() }
    }
}

/// A glyph with colours of its own, and whether that of the text is among them.
fn in_colour(f: &Face, gid: u16, px: f32, ink: Color, slant: bool) -> Option<(Glyph, bool)> {
    let t = f.tables()?;
    if !crate::colour::has(&t, gid) {
        return None;
    }
    let p = crate::colour::draw(&t, gid, px, ink, 0, if slant { 0.25 } else { 0.0 })?;
    let px: Vec<u32> = p.px.px.chunks_exact(4).map(|c| (c[3] as u32) << 24 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
    let cov = px.iter().map(|p| (p >> 24) as u8).collect();
    Some((Glyph { w: p.px.w, h: p.px.h, left: p.left, top: p.top, cov, px }, p.tinted))
}

/// A glyph drawn from its outline.
fn outlined(f: &Face, gid: u16, px: f32, lean: bool) -> Glyph {
    let scale = PxScale::from(px * f.font.height_unscaled() / f.upm);
    let g = GlyphId(gid).with_scale_and_position(scale, ab_glyph::point(0.0, 0.0));
    let outlined = if f.slant || lean {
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
    let Some(o) = outlined else { return Glyph::empty() };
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
        return Glyph { w, h, left, top, cov, px: Vec::new() };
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
    Glyph { w: wide, h, left, top, cov: out, px: Vec::new() }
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
        FontRule { family: family.into(), sources: vec![Source::Url(url.into())], weight, italic, ranges: ranges.into(), display: Default::default(), features: Default::default() }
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
            let wide = fonts.shape(stack, 24.0, "l l", (100.0, 50.0), 3.0, 1.0, &mut out, &mut Vec::new());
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
        // Without what pairs of letters do.
        let apart = Rc::new(Look { sets: [1, 0, 0, 0, 0, 0, 0, 2], ..Look::default() });
        let serif = fonts.resolve_as(&names(&["serif"]), 400, false, &apart, false);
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
        assert_eq!(fonts.shape(serif, 10.0, "\u{200B}\u{AD}", (0.0, 0.0), 0.0, 1.0, &mut out, &mut Vec::new()), 0.0);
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
        let plain = fonts.resolve(&names(&["serif"]), 400, false);
        assert_eq!(fonts.resolve(&names(&["serif"]), 450, false), plain);
        assert_ne!(fonts.resolve(&names(&["serif"]), 700, false), plain);
        assert_eq!(fonts.resolve(&names(&["serif"]), 700, false), fonts.resolve(&names(&["serif"]), 760, false));
    }

    #[test]
    fn words_measured_the_short_way_are_as_wide_as_the_long_way_says() {
        let mut fonts = Fonts::new();
        for family in ["serif", "sans-serif", "monospace"] {
            for css in ["normal", "none"] {
                let s = fonts.resolve_as(&names(&[family]), 400, false, &look(css), false);
                for word in ["AVAWATo.", "Typography,", "office", "x", "To AV fit", "r\u{E9}sum\u{E9}", ""] {
                    let long = fonts.measure(s, 16.0, word);
                    for _ in 0..2 {
                        assert_eq!(fonts.width(s, 16.0, 0.0, word), long, "{word} in {family}, {css}");
                    }
                }
                assert!(fonts.quick(s, "To").is_some());
                assert_eq!(fonts.width(s, 16.0, 2.0, "To"), fonts.measure(s, 16.0, "To") + 4.0);
                assert_eq!(fonts.width(s, 16.0, 2.0, "\u{E9}t\u{E9}"), fonts.measure(s, 16.0, "\u{E9}t\u{E9}") + 6.0);
            }
        }
    }

    /// Fonts with one of the page's own, "made", and what resolves it with a look.
    fn with(data: Vec<u8>) -> Fonts {
        let mut fonts = Fonts::new();
        fonts.set_web(vec![rule("made", (400, 400), false, &[], "u:made")]);
        fonts.remember("u:made".into(), Some(data));
        fonts.provide(0, Some("u:made".into()));
        fonts
    }
    fn look(css: &str) -> Rc<Look> {
        let mut l = Look::default();
        let toks = crate::css::tokenize(css);
        if let Some(s) = crate::look::settings(&toks) {
            l.settings = s;
        } else {
            let v: Vec<_> = toks.iter().filter(|t| !matches!(t, crate::css::Tok::Ws)).collect();
            match crate::look::variant(&v) {
                Some(sets) => l.sets[..7].copy_from_slice(&sets),
                None => l.sets[7] = crate::look::words(7, &v).expect("a word of font-kerning"),
            }
        }
        Rc::new(l)
    }

    #[test]
    fn pairs_of_letters_stand_closer_in_layout_and_when_drawn() {
        use crate::fontkit::{font, layout, pair};
        let mut fonts = with(font(&['A', 'V', 'o', ' '], 0, |_| 600, &[(b"GPOS", layout(&[(b"kern", 2, pair(1, 2, -100)), (b"dist", 2, pair(4, 1, -50))]))]));
        let s = fonts.resolve(&names(&["made"]), 400, false);
        assert_eq!(fonts.measure(s, 10.0, "AVA"), 17.0);
        assert_eq!(fonts.width(s, 10.0, 1.0, "AVA"), 20.0);
        assert_eq!(fonts.widths(s, 10.0, 0.0, "AVA"), [5.0, 6.0, 6.0]);
        assert_eq!((fonts.joint(s, 10.0, 'A', 'V'), fonts.joint(s, 10.0, 'V', 'A')), (-1.0, 0.0), "text that is put together piece by piece comes to the same");
        let mut out = Vec::new();
        assert_eq!(fonts.shape(s, 10.0, "AVA", (0.0, 0.0), 0.0, 1.0, &mut out, &mut Vec::new()), 17.0);
        assert_eq!(out[1].0.iter().map(|p| p.0).fold(f32::MAX, f32::min), 5.5);
        for css in ["none", "'kern' 0"] {
            let l = if css == "none" { Rc::new(Look { sets: [0, 0, 0, 0, 0, 0, 0, 2], ..Look::default() }) } else { look(css) };
            let off = fonts.resolve_as(&names(&["made"]), 400, false, &l, false);
            assert_eq!(fonts.measure(off, 10.0, "AVA"), 18.0, "{css}");
        }
    }

    #[test]
    fn letters_join_unless_they_are_set_apart_or_told_not_to() {
        use crate::fontkit::{font, layout, ligature, single};
        let mut fonts = with(font(&['f', 'i', 'x', '1', ' '], 2, |g| if g == 6 { 900 } else { 600 }, &[(b"GSUB", layout(&[(b"liga", 4, ligature(&[1, 2], 6)), (b"onum", 1, single(4, 7))]))]));
        let list = names(&["made"]);
        let s = fonts.resolve(&list, 400, false);
        let mut steps = Vec::new();
        fonts.steps(s, "xfi fix", &mut steps);
        assert_eq!(steps.iter().map(|s| (s.gid, s.chars)).collect::<Vec<_>>(), [(3, 1), (6, 2), (5, 1), (6, 2), (3, 1)]);
        assert_eq!(fonts.widths(s, 10.0, 0.0, "xfi"), [6.0, 4.5, 4.5], "a caret can stand in the middle");
        let apart = fonts.resolve_as(&list, 400, false, &Rc::default(), true);
        assert_eq!(fonts.width(apart, 10.0, 1.0, "fi"), 14.0);
        for css in ["none", "no-common-ligatures", "'liga' off"] {
            let off = fonts.resolve_as(&list, 400, false, &look(css), false);
            assert_eq!(fonts.measure(off, 10.0, "fi"), 12.0, "{css}");
        }
        for css in ["oldstyle-nums", "'onum'"] {
            let on = fonts.resolve_as(&list, 400, false, &look(css), false);
            fonts.steps(on, "1x", &mut steps);
            assert_eq!(steps[0].gid, 7, "{css}");
        }
        fonts.steps(s, "1x", &mut steps);
        assert_eq!(steps[0].gid, 4);
        // The rule that brings a font may say it too.
        let data = fonts.web_data["u:made"].clone();
        let mut fonts = Fonts::new();
        fonts.set_web(vec![FontRule { features: Rc::from([(*b"liga", 0), (*b"onum", 1)]), ..rule("own", (400, 400), false, &[], "u") }]);
        fonts.remember("u".into(), data);
        fonts.provide(0, Some("u".into()));
        let s = fonts.resolve(&names(&["own"]), 400, false);
        fonts.steps(s, "1fi", &mut steps);
        assert_eq!(steps.iter().map(|s| s.gid).collect::<Vec<_>>(), [7, 1, 2]);
    }

    #[test]
    fn small_capitals_come_from_the_font_or_from_its_large_ones() {
        use crate::fontkit::{font, layout, single};
        let list = names(&["made"]);
        let caps = look("small-caps");
        let mut fonts = with(font(&['a', 'A', ' '], 1, |g| if g == 4 { 500 } else { 1000 }, &[(b"GSUB", layout(&[(b"smcp", 1, single(1, 4))]))]));
        let s = fonts.resolve_as(&list, 400, false, &caps, false);
        assert_eq!(fonts.measure(s, 10.0, "Aa"), 15.0);
        let mut fonts = with(font(&['a', 'A', ' '], 0, |g| if g == 1 { 400 } else { 1000 }, &[]));
        let s = fonts.resolve_as(&list, 400, false, &caps, false);
        assert_eq!(fonts.measure(s, 10.0, "Aa"), 17.0);
        let all = fonts.resolve_as(&list, 400, false, &look("all-small-caps"), false);
        assert_eq!(fonts.measure(all, 10.0, "Aa"), 14.0);
        let mut steps = Vec::new();
        fonts.steps(s, "Aa", &mut steps);
        let high = |fonts: &mut Fonts, s: &Step| fonts.glyph_of(s, 100.0, Color::BLACK).h;
        assert_eq!((high(&mut fonts, &steps[0]), high(&mut fonts, &steps[1])), (70, 49));
        // Characters of private use are of any script.
        let mut fonts = with(font(&['\u{E001}', ' '], 1, |g| if g == 3 { 500 } else { 1000 }, &[(b"GSUB", layout(&[(b"smcp", 1, single(1, 3))]))]));
        let s = fonts.resolve_as(&list, 400, false, &caps, false);
        assert_eq!(fonts.measure(s, 10.0, "\u{E001}"), 5.0);
    }

    #[test]
    fn a_glyph_in_colour_is_drawn_so_and_follows_the_text_where_it_wants_to() {
        use crate::fontkit::{colr0, cpal, font};
        let data = font(&['A', 'B', ' '], 0, |_| 1000, &[(b"CPAL", cpal(&[[255, 0, 0, 255]])), (b"COLR", colr0(1, &[(1, 0), (2, 0xFFFF)]))]);
        let mut fonts = with(data);
        let s = fonts.resolve(&names(&["made"]), 400, false);
        let mut steps = Vec::new();
        fonts.steps(s, "AB", &mut steps);
        let green = Color { r: 0, g: 128, b: 0, a: 100 };
        let g = fonts.glyph_of(&steps[0], 10.0, green).clone();
        assert_eq!((g.w, g.h, g.px.len()), (10, 7, 70));
        assert_eq!((g.px[35], g.cov[35]), (0xFF00_8000, 255), "how see-through the text is, is for all of it at once");
        assert_eq!(fonts.glyph_of(&steps[0], 10.0, Color::rgb(0, 0, 255)).px[35], 0xFF00_00FF, "not kept from the last colour");
        assert!(fonts.glyph_of(&steps[1], 10.0, green).px.is_empty(), "the others of such a font are like any");
        let (mut out, mut pics) = (Vec::new(), Vec::new());
        fonts.shape(s, 10.0, "BA", (5.0, 20.0), 0.0, 1.0, &mut out, &mut pics);
        assert_eq!((out.len(), pics.len(), pics[0].at), (1, 1, (15.0, 20.0)));
        let (img, m) = fonts.pic(&pics[0], 2.0, green).unwrap();
        assert_eq!((img.w, img.h, m.apply((0.0, 0.0))), (18, 14, (15.5, 13.0)));
    }

    #[test]
    fn a_page_says_whether_signs_are_in_colour_or_not() {
        use crate::fontkit::{colr0, cpal, font};
        let (sign, face) = ('\u{2139}', '\u{1F600}');
        let mut fonts = Fonts::new();
        fonts.set_web(vec![rule("plain", (400, 400), false, &[], "p"), rule("colour", (400, 400), false, &[], "c")]);
        fonts.remember("p".into(), Some(font(&[' ', sign, face], 0, |_| 1000, &[])));
        fonts.remember("c".into(), Some(font(&[' ', sign, face], 0, |_| 500, &[(b"CPAL", cpal(&[[255, 0, 0, 255]])), (b"COLR", colr0(2, &[(2, 0)]))])));
        fonts.provide(0, Some("p".into()));
        fonts.provide(1, Some("c".into()));
        // How wide it is tells which font it is from. The colour font has only the sign in colour.
        let mut of = |families: [&str; 2], css: &str, c: char| {
            let s = fonts.resolve_as(&names(&families), 400, false, &look(css), false);
            fonts.measure(s, 1.0, &c.to_string())
        };
        for (css, first) in [("normal", 0.5), ("text", 1.0), ("emoji", 0.5), ("unicode", 1.0)] {
            assert_eq!(of(["colour", "plain"], css, sign), first, "{css}");
        }
        assert_eq!((of(["plain", "colour"], "normal", sign), of(["plain", "colour"], "emoji", sign)), (1.0, 0.5));
    }

    #[test]
    fn characters_that_are_one_emoji_are_one_glyph_and_one_step() {
        use crate::emoji::AS_PICTURE;
        use crate::fontkit::{colr0, cpal, font, layout, ligature};
        let (man, join, girl) = ('\u{1F468}', '\u{200D}', '\u{1F467}');
        let data = font(&[man, join, girl, ' '], 1, |g| if g == 2 { 0 } else { 1200 }, &[
            (b"GSUB", layout(&[(b"ccmp", 4, ligature(&[1, 2, 3], 5))])),
            (b"CPAL", cpal(&[[255, 0, 0, 255]])),
            (b"COLR", colr0(5, &[(1, 0)])),
        ]);
        let mut fonts = with(data);
        let s = fonts.resolve(&names(&["made"]), 400, false);
        let family = format!("{man}{join}{girl}");
        let mut steps = Vec::new();
        fonts.steps(s, &family, &mut steps);
        assert_eq!(steps.iter().map(|s| (s.gid, s.chars, s.whole)).collect::<Vec<_>>(), [(5, 3, true)]);
        assert_eq!(fonts.widths(s, 10.0, 1.0, &format!("{family}{girl}")), [13.0, 0.0, 0.0, 13.0]);
        // Without such a glyph the parts are shown side by side, and are still one.
        let other = format!("{girl}{join}{man}");
        fonts.steps(s, &other, &mut steps);
        assert_eq!(steps.iter().map(|s| (s.gid, s.chars)).collect::<Vec<_>>(), [(3, 3), (1, 0)], "the joiner itself is not drawn");
        assert_eq!(fonts.widths(s, 10.0, 0.0, &other), [24.0, 0.0, 0.0]);
        assert!(fonts.emoji.is_none(), "the system's large font is not read for what the page has");
        // The sign that asks for a picture may stand among them where the font does not know of it.
        let mut fonts = with(font(&[man, join, girl, AS_PICTURE, ' '], 1, |_| 1200, &[
            (b"GSUB", layout(&[(b"ccmp", 4, ligature(&[1, 2, 3], 6))])),
            (b"CPAL", cpal(&[[255, 0, 0, 255]])),
            (b"COLR", colr0(1, &[(3, 0)])),
        ]));
        let s = fonts.resolve(&names(&["made"]), 400, false);
        fonts.steps(s, &format!("{man}{AS_PICTURE}{join}{girl}"), &mut steps);
        assert_eq!(steps.iter().map(|s| (s.gid, s.chars)).collect::<Vec<_>>(), [(6, 4)]);
    }

    #[test]
    fn a_sign_is_a_picture_when_it_is_asked_for() {
        let of = |text: &str, look: Option<bool>| shown(&text.chars().collect::<Vec<_>>(), look, false);
        assert_eq!((of("\u{1F600}", None), of("\u{2764}", None)), (Some(false), None));
        assert_eq!((of("\u{2764}\u{FE0F}", None), of("\u{1F600}\u{FE0E}", None)), (Some(true), None));
        assert_eq!((of("\u{2764}", Some(true)), of("\u{1F600}", Some(false))), (Some(true), None));
        assert_eq!((of("1\u{FE0F}\u{20E3}", None), of("1\u{20E3}", None), of("", None)), (Some(true), None, None));
        assert_eq!(shown(&['\u{1F600}'], None, true), Some(true));
        assert_eq!((of("\u{261D}\u{1F3FD}", None), of("\u{2764}\u{FE0F}", Some(false))), (Some(true), Some(true)));
    }
}
