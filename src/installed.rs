//! The fonts of this machine, by the names they have in themselves: which families there are, and for
//! each face how heavy, wide and slanted it is. Only the tables that say so are read.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// An axis of a variable font: its letters, and the least, the usual and the greatest place on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub tag: [u8; 4],
    pub min: f32,
    pub usual: f32,
    pub max: f32,
}

/// One face of a file.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub path: PathBuf,
    pub index: u32,
    /// The families it is in, in every language: that of all its weights, and the older one of four faces at most.
    pub families: Vec<String>,
    /// The names it has for itself alone.
    pub own: Vec<String>,
    pub weight: u16,
    /// In percent.
    pub width: f32,
    pub italic: bool,
    pub axes: Vec<Axis>,
    /// Families that are certain places of a variable font: "sitka banner".
    pub parts: Vec<(String, Vec<([u8; 4], f32)>)>,
}

/// Table widths of OS/2, in percent.
const WIDTHS: [f32; 9] = [50.0, 62.5, 75.0, 87.5, 100.0, 112.5, 125.0, 150.0, 200.0];
/// What a named place of a variable font is called for how heavy, wide or slanted it is.
const WORDS: [&str; 24] = [
    "thin", "hairline", "extralight", "ultralight", "light", "semilight", "demilight", "book", "regular", "roman", "normal", "medium", "demibold", "semibold", "bold", "extrabold", "ultrabold", "black", "heavy", "italic",
    "oblique", "condensed", "semicondensed", "expanded",
];

/// All faces in these files.
pub fn read(files: Vec<PathBuf>) -> Vec<Entry> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let mut mine = Vec::new();
                while let Some(f) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    mine.extend(faces(f).unwrap_or_default());
                }
                done.lock().unwrap().extend(mine);
            });
        }
    });
    let mut all = done.into_inner().unwrap();
    all.sort_by(|a: &Entry, b| (&a.path, a.index).cmp(&(&b.path, b.index)));
    all
}

/// The files of the folders Windows keeps fonts in: for everybody, and for whoever is using it.
#[cfg(windows)]
pub fn files() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())).join("Fonts")];
    dirs.extend(std::env::var("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Microsoft\\Windows\\Fonts")));
    let known = |p: &PathBuf| p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["ttf", "ttc", "otf", "otc"].iter().any(|k| e.eq_ignore_ascii_case(k)));
    dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().filter_map(|f| Some(f.ok()?.path())).filter(known).collect()
}

#[cfg(not(windows))]
pub fn files() -> Vec<PathBuf> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let mut files: Vec<PathBuf> = db.faces().filter_map(|f| if let fontdb::Source::File(p) = &f.source { Some(p.clone()) } else { None }).collect();
    files.sort();
    files.dedup();
    files
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn faces(path: &Path) -> Option<Vec<Entry>> {
    let mut f = File::open(path).ok()?;
    let mut part = |at: u32, len: usize| -> Option<Vec<u8>> {
        f.seek(SeekFrom::Start(at as u64)).ok()?;
        let mut b = Vec::with_capacity(len);
        Read::by_ref(&mut f).take(len as u64).read_to_end(&mut b).ok()?;
        Some(b)
    };
    // The list of tables is at the start of most files, so one look is enough.
    let head = part(0, 1024)?;
    let starts: Vec<u32> = if head.starts_with(b"ttcf") { (0..be32(&head, 8)?.min(64) as usize).filter_map(|i| be32(&head, 12 + 4 * i)).collect() } else { vec![0] };
    let mut out = Vec::new();
    for (index, start) in starts.into_iter().enumerate() {
        let list = if start == 0 { head.clone() } else { part(start, 1024)? };
        let table = |tag: &[u8; 4]| (0..be16(&list, 4)? as usize).map(|i| 12 + 16 * i).find(|&at| list.get(at..at + 4) == Some(tag)).and_then(|at| Some((be32(&list, at + 8)?, be32(&list, at + 12)?)));
        let mut get = |tag: &[u8; 4]| table(tag).filter(|t| t.1 < 1 << 20).and_then(|(at, len)| part(at, len as usize)).unwrap_or_default();
        out.extend(entry(path, index as u32, &get(b"name"), &get(b"OS/2"), &get(b"fvar")));
    }
    Some(out)
}

fn entry(path: &Path, index: u32, name: &[u8], os2: &[u8], fvar: &[u8]) -> Option<Entry> {
    let store = be16(name, 4)? as usize;
    let mut names: Vec<(u16, String)> = Vec::new();
    for i in 0..be16(name, 2)? as usize {
        let field = |k: usize| be16(name, 6 + 12 * i + 2 * k);
        let (Some(platform), Some(language), Some(id), Some(len), Some(at)) = (field(0), field(2), field(3), field(4), field(5)) else { break };
        let Some(raw) = name.get(store + at as usize..store + at as usize + len as usize) else { continue };
        let text = match platform {
            0 | 3 => String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
            1 if language == 0 && raw.is_ascii() => String::from_utf8_lossy(raw).into_owned(),
            _ => continue,
        };
        let found = (id, text.trim().to_ascii_lowercase());
        if !found.1.is_empty() && !names.contains(&found) {
            names.push(found);
        }
    }
    let of = |ids: &[u16]| ids.iter().flat_map(|id| names.iter().filter(move |n| n.0 == *id).map(|n| n.1.clone())).collect::<Vec<_>>();
    let mut families = of(&[16, 21, 1]);
    let mut seen = Vec::new();
    families.retain(|f| !seen.contains(f) && { seen.push(f.clone()); true });
    let chosen = be16(os2, 62).unwrap_or(0);
    let mut e = Entry {
        path: path.to_path_buf(),
        index,
        own: of(&[4, 6]),
        weight: be16(os2, 4).filter(|w| (1..=1000).contains(w)).unwrap_or(400),
        width: be16(os2, 6).and_then(|w| WIDTHS.get((w as usize).checked_sub(1)?)).copied().unwrap_or(100.0),
        italic: chosen & (1 | 1 << 9) != 0,
        ..Entry::default()
    };
    if let (Some(first), Some(count), Some(places), Some(size)) = (be16(fvar, 4), be16(fvar, 8), be16(fvar, 12), be16(fvar, 14)) {
        let fixed = |at: usize| be32(fvar, at).map(|v| v as i32 as f32 / 65536.0);
        let first = first as usize;
        for at in (0..count as usize).map(|i| first + 20 * i) {
            let (Some(tag), Some(min), Some(usual), Some(max)) = (fvar.get(at..at + 4), fixed(at + 4), fixed(at + 8), fixed(at + 12)) else { break };
            e.axes.push(Axis { tag: tag.try_into().ok()?, min, usual, max });
        }
        let optical = e.axes.iter().any(|a| &a.tag == b"opsz");
        let base = names.iter().find(|n| n.0 == 16).or(names.iter().find(|n| n.0 == 1)).map(|n| n.1.clone()).unwrap_or_default();
        for at in (0..places as usize).map(|i| first + 20 * count as usize + size as usize * i) {
            let Some(called) = be16(fvar, at).and_then(|id| names.iter().find(|n| n.0 == id)) else { continue };
            let at: Vec<([u8; 4], f32)> = e.axes.iter().enumerate().filter_map(|(k, a)| Some((a.tag, fixed(at + 4 + 4 * k)?))).collect();
            if optical {
                // What is left without the words for weight is the size it is for.
                let size: Vec<&str> = called.1.split(' ').filter(|w| !WORDS.contains(w)).collect();
                let part = format!("{base} {}", size.join(" "));
                if !size.is_empty() && !e.parts.iter().any(|p| p.0 == part) {
                    e.parts.push((part, at.iter().filter(|c| &c.0 == b"opsz").copied().collect()));
                }
            }
            let part = format!("{base} {}", called.1);
            if !e.parts.iter().any(|p| p.0 == part) {
                e.parts.push((part, at));
            }
        }
        // A font for many sizes has no family that is all of them.
        if optical {
            families.clear();
        }
    }
    e.families = families;
    (!e.families.is_empty() || !e.parts.is_empty()).then_some(e)
}

/// How far a face is from what is asked for, first in width, then in slant, then in weight, in the
/// order CSS prefers them (CSS Fonts 4, 5.2). Each is a range, of one place for most faces.
pub fn distance(want: (f32, f32, f32), width: (f32, f32), slope: (f32, f32), weight: (f32, f32)) -> (f32, f32, f32) {
    const FAR: f32 = 10_000.0;
    let from = |w: f32, (lo, hi): (f32, f32), up_first: bool| {
        if lo <= w && w <= hi {
            0.0
        } else if lo > w {
            lo - w + if up_first { 0.0 } else { FAR }
        } else {
            w - hi + if up_first { FAR } else { 0.0 }
        }
    };
    let (wide, lean, heavy) = want;
    let italic = crate::look::ITALIC;
    let upright = if lean >= 0.0 { lean >= italic } else { lean > -italic };
    let of_weight = if (400.0..=500.0).contains(&heavy) {
        // As far as 500 upwards, then downwards, then further up.
        match weight {
            (lo, hi) if lo <= heavy && heavy <= hi => 0.0,
            (lo, _) if lo > heavy && lo <= 500.0 => lo - heavy,
            (lo, _) if lo > heavy => lo - heavy + 2.0 * FAR,
            (_, hi) => heavy - hi + FAR,
        }
    } else {
        from(heavy, weight, heavy > 500.0)
    };
    (from(wide, width, wide > 100.0), from(lean, slope, upright), of_weight)
}

/// The face of a family that is nearest, and what is fixed in it by the name that was asked for.
pub fn find<'a>(all: &'a [Entry], family: &str, want: (f32, f32, f32)) -> Option<(&'a Entry, &'a [([u8; 4], f32)])> {
    let mut best: Option<((f32, f32, f32), (&Entry, &[([u8; 4], f32)]))> = None;
    let mut see = |e: &'a Entry, fixed: &'a [([u8; 4], f32)]| {
        let range = |tag: &[u8; 4], own: f32| match (fixed.iter().find(|f| &f.0 == tag), e.axes.iter().find(|a| &a.tag == tag)) {
            (Some(f), _) => (f.1, f.1),
            (_, Some(a)) => (a.min, a.max),
            _ => (own, own),
        };
        let slope = if e.italic { crate::look::ITALIC } else { 0.0 };
        let d = distance(want, range(b"wdth", e.width), (slope, slope), range(b"wght", e.weight as f32));
        if best.as_ref().is_none_or(|b| d < b.0) {
            best = Some((d, (e, fixed)));
        }
    };
    all.iter().filter(|e| e.families.iter().any(|f| f == family)).for_each(|e| see(e, &[]));
    all.iter().flat_map(|e| e.parts.iter().filter(|p| p.0 == family).map(move |p| (e, &p.1[..]))).for_each(|(e, p)| see(e, p));
    best.map(|b| b.1)
}
