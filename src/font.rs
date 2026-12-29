//! Font loading, metrics and glyph rasterisation.
//!
//! Start-up cost matters: well-known families are loaded straight from their
//! usual file locations, and the (slow) system font scan only happens the
//! first time a page asks for a family we cannot find that way.

use ab_glyph::{Font, FontVec, GlyphId, PxScale};
use std::collections::HashMap;
use std::path::PathBuf;

pub struct Face {
    font: FontVec,
    upm: f32,
    pub ascent: f32,  // in em units
    pub descent: f32, // positive, in em units
    pub line_gap: f32,
    ascii_adv: [f32; 128], // in em units
    ascii_gid: [u16; 128],
}

pub struct Glyph {
    pub w: usize,
    pub h: usize,
    pub left: i32,
    pub top: i32,
    pub cov: Vec<u8>,
}

pub struct Fonts {
    faces: Vec<Face>,
    by_key: HashMap<(String, bool, bool), Option<usize>>,
    by_path: HashMap<(PathBuf, u32), usize>,
    db: Option<fontdb::Database>,
    glyphs: HashMap<(u32, u16, u32), Glyph>,
    fallback: Option<usize>,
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
        Fonts { faces: Vec::new(), by_key: HashMap::new(), by_path: HashMap::new(), db: None, glyphs: HashMap::new(), fallback: None }
    }

    fn add_face(&mut self, data: Vec<u8>, index: u32) -> Option<usize> {
        let font = FontVec::try_from_vec_and_index(data, index).ok()?;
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
        };
        self.faces.push(face);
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

    /// Resolve a CSS font-family list to a face index.
    pub fn resolve(&mut self, families: &[String], weight: u16, italic: bool) -> usize {
        let bold = weight >= 600;
        for fam in families {
            let list: &[&str] = match fam.as_str() {
                "serif" => SERIF,
                "sans-serif" | "system-ui" | "ui-sans-serif" | "-apple-system" | "blinkmacsystemfont" => SANS,
                "monospace" | "ui-monospace" => MONO,
                "cursive" | "fantasy" => SANS,
                "helvetica" => &["helvetica", "arial", "liberation sans", "dejavu sans"],
                "times" => &["times", "times new roman", "liberation serif", "dejavu serif"],
                "courier" => &["courier new", "liberation mono", "dejavu sans mono", "courier"],
                _ => &[],
            };
            if list.is_empty() {
                if let Some(i) = self.find_named(fam, bold, italic) {
                    return i;
                }
            } else {
                for cand in list {
                    if let Some(i) = self.find_named(cand, bold, italic) {
                        return i;
                    }
                }
            }
        }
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

    pub fn face(&self, i: usize) -> &Face {
        &self.faces[i]
    }

    pub fn advance(&self, face: usize, px: f32, ch: char) -> f32 {
        let f = &self.faces[face];
        if (ch as u32) < 128 && ch >= ' ' {
            return f.ascii_adv[ch as usize] * px;
        }
        if ch == '\u{A0}' {
            return f.ascii_adv[32] * px;
        }
        f.font.h_advance_unscaled(f.font.glyph_id(ch)) / f.upm * px
    }

    pub fn measure(&self, face: usize, px: f32, text: &str) -> f32 {
        let f = &self.faces[face];
        let mut w = 0.0;
        for ch in text.chars() {
            if (ch as u32) < 128 {
                w += f.ascii_adv[ch as usize];
            } else if ch == '\u{A0}' {
                w += f.ascii_adv[32];
            } else {
                w += f.font.h_advance_unscaled(f.font.glyph_id(ch)) / f.upm;
            }
        }
        w * px
    }

    /// Rasterise (or fetch from cache) the glyph for `ch` at `px` em size.
    pub fn glyph(&mut self, face: usize, px: f32, ch: char) -> &Glyph {
        let f = &self.faces[face];
        let gid = if (ch as u32) < 128 && ch >= ' ' { f.ascii_gid[ch as usize] } else { f.font.glyph_id(ch).0 };
        let key = (face as u32, gid, px.to_bits());
        self.glyphs.entry(key).or_insert_with(|| {
            let scale = PxScale::from(px * f.font.height_unscaled() / f.upm);
            let g = GlyphId(gid).with_scale_and_position(scale, ab_glyph::point(0.0, 0.0));
            match f.font.outline_glyph(g) {
                Some(o) => {
                    let b = o.px_bounds();
                    let (w, h) = (b.width().ceil() as usize, b.height().ceil() as usize);
                    let mut cov = vec![0u8; w * h];
                    o.draw(|x, y, c| {
                        let i = y as usize * w + x as usize;
                        if i < cov.len() {
                            cov[i] = (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                        }
                    });
                    Glyph { w, h, left: b.min.x.floor() as i32, top: b.min.y.floor() as i32, cov }
                }
                None => Glyph { w: 0, h: 0, left: 0, top: 0, cov: Vec::new() },
            }
        })
    }
}
