//! Small fonts made for tests: squares for letters, and the tables that the test is about.

/// Numbers written as a font has them.
#[derive(Default, Clone)]
pub struct W(pub Vec<u8>);

impl W {
    pub fn b(mut self, v: &[u8]) -> W {
        self.0.extend(v);
        self
    }
    pub fn h(mut self, v: &[i32]) -> W {
        v.iter().for_each(|v| self.0.extend((*v as u16).to_be_bytes()));
        self
    }
    pub fn l(mut self, v: &[u32]) -> W {
        v.iter().for_each(|v| self.0.extend(v.to_be_bytes()));
        self
    }
    pub fn b24(mut self, v: u32) -> W {
        self.0.extend(&v.to_be_bytes()[1..]);
        self
    }
}

pub fn w() -> W {
    W::default()
}

/// A font of `chars`, the nth of which has glyph n + 1, and after them `more` glyphs that no character has.
/// 1000 units to the em; each glyph is as wide as `wide` says, and a square from the baseline
/// to 700 that leaves 50 on either side.
pub fn font(chars: &[char], more: usize, wide: impl Fn(usize) -> u16, tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let n = 1 + chars.len() + more;
    let (mut glyf, mut loca) = (W::default(), vec![0u32]);
    for g in 0..n {
        let right = wide(g) as i32 - 50;
        if right > 50 {
            glyf = glyf.h(&[1, 50, 0, right, 700, 3, 0]).b(&[1, 1, 1, 1]).h(&[50, right - 50, 0, 50 - right, 0, 0, 700, 0]);
        }
        loca.push(glyf.0.len() as u32);
    }
    let mut map: Vec<(char, usize)> = chars.iter().copied().zip(1..).collect();
    map.sort();
    let groups: Vec<u32> = map.iter().flat_map(|&(c, g)| [c as u32, c as u32, g as u32]).collect();
    let cmap = w().h(&[0, 1, 3, 10]).l(&[12]).h(&[12, 0]).l(&[16 + map.len() as u32 * 12, 0, map.len() as u32]).l(&groups);
    let mut all: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"head", w().h(&[1, 0]).l(&[0, 0, 0x5F0F_3CF5]).h(&[0, 1000]).l(&[0; 4]).h(&[0, 0, 1000, 1000, 0, 8, 2, 1, 0]).0),
        (*b"hhea", w().h(&[1, 0, 800, -200, 0, 1000, 0, 0, 1000, 1, 0, 0, 0, 0, 0, 0, 0, n as i32]).0),
        (*b"maxp", w().h(&[1, 0, n as i32, 4, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]).0),
        (*b"hmtx", (0..n).fold(w(), |t, g| t.h(&[wide(g) as i32, 50])).0),
        (*b"cmap", cmap.0),
        (*b"loca", w().l(&loca).0),
        (*b"glyf", glyf.0),
    ];
    all.extend(tables.iter().map(|(t, d)| (**t, d.clone())));
    all.sort_by_key(|t| t.0);
    let mut out = w().l(&[0x0001_0000]).h(&[all.len() as i32, 0, 0, 0]);
    let mut at = 12 + 16 * all.len();
    for (tag, data) in &all {
        out = out.b(tag).l(&[0, at as u32, data.len() as u32]);
        at += data.len().next_multiple_of(4);
    }
    for (_, data) in &all {
        out = out.b(data).b(&vec![0; data.len().next_multiple_of(4) - data.len()]);
    }
    out.0
}

/// The address of a font in which every ASCII character is half as wide as the font is high.
pub fn even() -> String {
    let chars: Vec<char> = (' '..='~').collect();
    format!("data:font/ttf;base64,{}", crate::socket::base64(&font(&chars, 0, |_| 500, &[])))
}

/// The address of a variable font that shows by the widths of some letters, a thousand units each, where
/// on an axis it is: `w` for the weight, `d` for the width, `s` for the slant, `o` for the size and `i` for italic.
pub fn meter() -> String {
    // Each with its least, usual and greatest place, and how much wider the letter is at either end.
    const AXES: [(&[u8; 4], char, [i32; 3], [i32; 2]); 5] =
        [(b"wght", 'w', [100, 400, 900], [-300, 500]), (b"wdth", 'd', [50, 100, 200], [-500, 1000]), (b"slnt", 's', [-20, 0, 0], [200, 0]), (b"opsz", 'o', [8, 14, 144], [-60, 1300]), (b"ital", 'i', [0, 0, 1], [0, 500])];
    let chars: Vec<char> = (' '..='~').collect();
    let n = AXES.len() as i32;
    let fvar = AXES.iter().fold(w().h(&[1, 0, 16, 2, n, 20, 0, 4 + 4 * n]), |t, a| t.b(a.0).l(&a.2.map(|v| (v as u32) << 16)).h(&[0, 256])).0;
    // A region for each half of each axis: from the usual place to its end.
    let mut regions = w().h(&[n, 2 * n]);
    for r in 0..2 * n {
        for a in 0..n {
            regions = regions.h(&if a != r / 2 { [0, 0, 0] } else if r % 2 == 0 { [-0x4000, -0x4000, 0] } else { [0, 0x4000, 0x4000] });
        }
    }
    let mut rows = w().h(&[chars.len() as i32 + 1, 2 * n, 2 * n]).h(&(0..2 * n).collect::<Vec<_>>()).h(&vec![0; 2 * n as usize]);
    for c in &chars {
        for a in &AXES {
            rows = rows.h(&if a.1 == *c { a.3 } else { [0, 0] });
        }
    }
    let hvar = w().h(&[1, 0]).l(&[20, 0, 0, 0]).h(&[1]).l(&[12]).h(&[1]).l(&[12 + regions.0.len() as u32]).b(&regions.0).b(&rows.0).0;
    format!("data:font/ttf;base64,{}", crate::socket::base64(&font(&chars, 0, |_| 1000, &[(b"fvar", fvar), (b"HVAR", hvar)])))
}

/// GSUB or GPOS: for the script `latn`, each feature with its lookup's type and only subtable.
pub fn layout(features: &[(&[u8; 4], i32, Vec<u8>)]) -> Vec<u8> {
    let n = features.len() as i32;
    let order: Vec<i32> = (0..n).collect();
    // Version, then where the scripts, the features and the lookups are.
    let scripts = w().h(&[1]).b(b"latn").h(&[8, 4, 0, 0, 0xFFFF, n]).h(&order).0;
    let mut list = w().h(&[n]);
    for (i, f) in features.iter().enumerate() {
        list = list.b(f.0).h(&[2 + 6 * n + 6 * i as i32]);
    }
    for i in 0..n {
        list = list.h(&[0, 1, i]);
    }
    let mut lookups = w().h(&[n]);
    let mut at = 2 + 2 * n;
    for f in features {
        lookups = lookups.h(&[at]);
        at += 8 + f.2.len() as i32;
    }
    for f in features {
        lookups = lookups.h(&[f.1, 0, 1, 8]).b(&f.2);
    }
    let second = 10 + scripts.len() as i32;
    w().h(&[1, 0, 10, second, second + list.0.len() as i32]).b(&scripts).b(&list.0).b(&lookups.0).0
}

/// A coverage table of glyphs in order.
pub fn coverage(glyphs: &[i32]) -> Vec<u8> {
    w().h(&[1, glyphs.len() as i32]).h(glyphs).0
}

/// A lookup of type 4: `parts`, one after another, become the glyph `to`.
pub fn ligature(parts: &[i32], to: i32) -> Vec<u8> {
    w().h(&[1, 8, 1, 14]).b(&coverage(&parts[..1])).h(&[1, 4, to, parts.len() as i32]).h(&parts[1..]).0
}

/// A lookup of type 1: one glyph becomes another.
pub fn single(from: i32, to: i32) -> Vec<u8> {
    w().h(&[2, 8, 1, to]).b(&coverage(&[from])).0
}

/// A lookup of GPOS of type 2: how much further the second of two glyphs stands.
pub fn pair(a: i32, b: i32, by: i32) -> Vec<u8> {
    w().h(&[1, 12, 4, 0, 1, 18]).b(&coverage(&[a])).h(&[1, b, by]).0
}

/// CPAL with one palette.
pub fn cpal(colours: &[[u8; 4]]) -> Vec<u8> {
    let n = colours.len() as i32;
    colours.iter().fold(w().h(&[0, n, 1, n]).l(&[14]).h(&[0]), |t, c| t.b(&[c[2], c[1], c[0], c[3]])).0
}

/// COLR version 0: the layers of one glyph, each a glyph and a colour of the palette.
pub fn colr0(glyph: i32, layers: &[(i32, i32)]) -> Vec<u8> {
    let n = layers.len() as i32;
    layers.iter().fold(w().h(&[0, 1]).l(&[14, 20]).h(&[n, glyph, 0, n]), |t, l| t.h(&[l.0, l.1])).0
}

/// COLR version 1: one glyph with a paint, which has what it refers to behind it.
pub fn colr1(glyph: i32, paint: &[u8]) -> Vec<u8> {
    w().h(&[1, 0]).l(&[0, 0]).h(&[0]).l(&[34, 0, 0, 0, 0]).l(&[1]).h(&[glyph]).l(&[10]).b(paint).0
}
