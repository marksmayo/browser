//! Colour spaces (PDF 32000-1, 8.6). Everything ends as red, green and blue from 0 to 1.
//! Calibrated and profiled spaces are taken for the device space with as many components: no
//! profile is read.

use super::file::File;
use super::function::Function;
use super::object::{Dict, Obj};
use std::rc::Rc;

pub enum Space {
    Gray,
    Rgb,
    Cmyk,
    Lab { white: [f32; 3], range: [f32; 4] },
    /// A palette, already as red, green and blue.
    Indexed(Vec<[f32; 3]>),
    /// Separation and DeviceN: inks, turned into another space by a function.
    Tint { n: usize, alt: Rc<Space>, func: Function, none: bool },
    /// Patterns, with the space of the colour of an uncoloured one.
    Pattern(Option<Rc<Space>>),
}

/// Cyan, magenta, yellow and black as a press prints them on white paper: a fit to the
/// measurements of a common press profile. The numbers are those of pdf.js (Mozilla, Apache License 2.0).
pub fn cmyk(c: f32, m: f32, y: f32, k: f32) -> [f32; 3] {
    let (c, m, y, k) = (c.clamp(0.0, 1.0), m.clamp(0.0, 1.0), y.clamp(0.0, 1.0), k.clamp(0.0, 1.0));
    let r = 255.0
        + c * (-4.387_332_4 * c + 54.486_15 * m + 18.822_905 * y + 212.256_62 * k - 285.233_1)
        + m * (1.714_976_3 * m - 5.609_673_7 * y - 17.873_87 * k - 5.497_006_4)
        + y * (-2.521_734 * y - 21.248_923 * k + 17.511_927)
        + k * (-21.861_221 * k - 189.481_8);
    let g = 255.0
        + c * (8.841_041 * c + 60.118_027 * m + 6.871_425_6 * y + 31.159_1 * k - 79.297_084)
        + m * (-15.310_361 * m + 17.575_251 * y + 131.352_51 * k - 190.945_33)
        + y * (4.444_339 * y + 9.863_286 * k - 24.867_416)
        + k * (-20.737_325 * k - 187.804_54);
    let b = 255.0
        + c * (0.884_252_24 * c + 8.078_677_5 * m + 30.899_783 * y - 0.238_832_39 * k - 14.183_577)
        + m * (10.495_933 * m + 63.023_785 * y + 50.606_958 * k - 112.238_84)
        + y * (0.032_960_41 * y + 115.603_84 * k - 193.582_09)
        + k * (-22.338_168 * k - 180.126_14);
    [(r / 255.0).clamp(0.0, 1.0), (g / 255.0).clamp(0.0, 1.0), (b / 255.0).clamp(0.0, 1.0)]
}

fn lab(white: &[f32; 3], l: f32, a: f32, b: f32) -> [f32; 3] {
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let g = |t: f32| if t > 6.0 / 29.0 { t * t * t } else { 3.0 * (6.0f32 / 29.0).powi(2) * (t - 4.0 / 29.0) };
    // Whatever white it was measured against, it is shown against that of the screen.
    let _ = white;
    let (x, y, z) = (g(fx) * 0.9642, g(fy), g(fz) * 0.8249);
    let lin = [3.133_856 * x - 1.616_866_7 * y - 0.490_614_6 * z, -0.978_768_4 * x + 1.916_141_5 * y + 0.033_454 * z, 0.071_945_3 * x - 0.228_991_4 * y + 1.405_242_7 * z];
    lin.map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
    })
}

impl Space {
    /// The space an object names. `named` is the page's or form's own list of spaces by name.
    pub fn load(file: &File, o: &Obj, named: Option<&Dict>) -> Option<Rc<Space>> {
        Space::load_at(file, o, named, 0)
    }

    fn load_at(file: &File, o: &Obj, named: Option<&Dict>, depth: usize) -> Option<Rc<Space>> {
        if depth > 8 {
            return None;
        }
        let o = file.resolve(o);
        let by_count = |n: i64| match n {
            1 => Some(Rc::new(Space::Gray)),
            3 => Some(Rc::new(Space::Rgb)),
            4 => Some(Rc::new(Space::Cmyk)),
            _ => None,
        };
        if let Some(name) = o.name() {
            return match name {
                "DeviceGray" | "G" | "CalGray" => Some(Rc::new(Space::Gray)),
                "DeviceRGB" | "RGB" | "CalRGB" => Some(Rc::new(Space::Rgb)),
                "DeviceCMYK" | "CMYK" | "CalCMYK" => Some(Rc::new(Space::Cmyk)),
                "Pattern" => Some(Rc::new(Space::Pattern(None))),
                _ => Space::load_at(file, named?.get(name)?, None, depth + 1),
            };
        }
        let a = o.array()?;
        let at = |i: usize| a.get(i).map(|o| file.resolve(o)).unwrap_or(Obj::Null);
        match at(0).name()? {
            "DeviceGray" | "G" | "CalGray" => Some(Rc::new(Space::Gray)),
            "DeviceRGB" | "RGB" | "CalRGB" => Some(Rc::new(Space::Rgb)),
            "DeviceCMYK" | "CMYK" | "CalCMYK" => Some(Rc::new(Space::Cmyk)),
            "Lab" => {
                let d = at(1);
                let d = d.dict()?;
                let white = file.at(d, "WhitePoint").nums();
                let range = file.at(d, "Range").nums();
                Some(Rc::new(Space::Lab {
                    white: if white.len() == 3 { [white[0], white[1], white[2]] } else { [0.9642, 1.0, 0.8249] },
                    range: if range.len() == 4 { [range[0], range[1], range[2], range[3]] } else { [-100.0, 100.0, -100.0, 100.0] },
                }))
            }
            "ICCBased" => {
                let s = at(1);
                let d = s.dict()?;
                // The profile is not read: the device space with as many components stands in,
                // or the one the stream itself names as its stand-in.
                let n = file.at(d, "N").int().unwrap_or(0);
                let alt = d.get("Alternate").and_then(|alt| Space::load_at(file, alt, named, depth + 1)).filter(|s| s.n() as i64 == n && !matches!(**s, Space::Pattern(_)));
                alt.or_else(|| by_count(n))
            }
            "Indexed" | "I" => {
                let base = Space::load_at(file, &at(1), named, depth + 1)?;
                let high = at(2).int()?.clamp(0, 255) as usize;
                let table = match at(3) {
                    Obj::Str(s) => s.to_vec(),
                    Obj::Stream(s) => file.stream_bytes(&s),
                    _ => return None,
                };
                let n = base.n();
                if n == 0 || matches!(*base, Space::Pattern(_) | Space::Indexed(_)) {
                    return None;
                }
                let ranges = base.decode(8);
                let colours = (0..=high)
                    .map(|i| {
                        let c: Vec<f32> = (0..n).map(|k| table.get(i * n + k).map_or(0.0, |&b| ranges[k].0 + b as f32 / 255.0 * (ranges[k].1 - ranges[k].0))).collect();
                        base.rgb(&c)
                    })
                    .collect();
                Some(Rc::new(Space::Indexed(colours)))
            }
            kind @ ("Separation" | "DeviceN") => {
                let names = at(1);
                let (n, none) = match &names {
                    Obj::Name(n) => (1, &**n == "None"),
                    Obj::Array(a) => (a.len(), !a.is_empty() && a.iter().all(|o| file.resolve(o).name() == Some("None"))),
                    _ => return None,
                };
                if n == 0 || n > 32 || (kind == "Separation" && n != 1) {
                    return None;
                }
                let alt = Space::load_at(file, &at(2), named, depth + 1)?;
                if matches!(*alt, Space::Pattern(_) | Space::Tint { .. }) {
                    return None;
                }
                let func = Function::load(file, &at(3))?;
                Some(Rc::new(Space::Tint { n, alt, func, none }))
            }
            "Pattern" => Some(Rc::new(Space::Pattern(a.get(1).and_then(|u| Space::load_at(file, u, named, depth + 1))))),
            _ => None,
        }
    }

    /// How many numbers a colour in it has.
    pub fn n(&self) -> usize {
        match self {
            Space::Gray | Space::Indexed(_) => 1,
            Space::Rgb | Space::Lab { .. } => 3,
            Space::Cmyk => 4,
            Space::Tint { n, .. } => *n,
            Space::Pattern(under) => under.as_ref().map_or(0, |u| u.n()),
        }
    }

    /// The colour a space starts with (8.6.3 and on): black, or all of every ink.
    pub fn initial(&self) -> Vec<f32> {
        match self {
            Space::Cmyk => vec![0.0, 0.0, 0.0, 1.0],
            Space::Tint { n, .. } => vec![1.0; *n],
            other => vec![0.0; other.n()],
        }
    }

    /// What the numbers of a sample of a picture run between, when the picture does not say (8.9.5.2).
    pub fn decode(&self, bpc: u32) -> Vec<(f32, f32)> {
        match self {
            Space::Indexed(_) => vec![(0.0, ((1u32 << bpc.min(16)) - 1) as f32)],
            Space::Lab { range, .. } => vec![(0.0, 100.0), (range[0], range[1]), (range[2], range[3])],
            other => vec![(0.0, 1.0); other.n()],
        }
    }

    pub fn rgb(&self, c: &[f32]) -> [f32; 3] {
        let at = |i: usize| c.get(i).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
        match self {
            Space::Gray => [at(0).clamp(0.0, 1.0); 3],
            Space::Rgb => [at(0).clamp(0.0, 1.0), at(1).clamp(0.0, 1.0), at(2).clamp(0.0, 1.0)],
            Space::Cmyk => cmyk(at(0), at(1), at(2), at(3)),
            Space::Lab { white, range } => lab(white, at(0).clamp(0.0, 100.0), at(1).clamp(range[0], range[1]), at(2).clamp(range[2], range[3])),
            Space::Indexed(table) => table.get(at(0).max(0.0) as usize).or(table.last()).copied().unwrap_or([0.0; 3]),
            Space::Tint { n, alt, func, .. } => {
                let input: Vec<f32> = (0..*n).map(|i| at(i).clamp(0.0, 1.0)).collect();
                alt.rgb(&func.eval(&input))
            }
            Space::Pattern(_) => [0.0; 3],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() <= by)
    }

    #[test]
    fn colours_come_out_as_red_green_and_blue() {
        // 8.6.4: the device spaces.
        assert_eq!(Space::Gray.rgb(&[0.5]), [0.5; 3]);
        assert_eq!(Space::Rgb.rgb(&[1.0, 0.5, 2.0]), [1.0, 0.5, 1.0]);
        // No ink is white; all the black is nearly black; cyan is cyan.
        assert_eq!(cmyk(0.0, 0.0, 0.0, 0.0), [1.0; 3]);
        assert!(near(cmyk(0.0, 0.0, 0.0, 1.0), [0.15, 0.15, 0.17], 0.06), "{:?}", cmyk(0.0, 0.0, 0.0, 1.0));
        assert!(near(cmyk(1.0, 0.0, 0.0, 0.0), [0.0, 0.7, 0.93], 0.08), "{:?}", cmyk(1.0, 0.0, 0.0, 0.0));
        assert!(near(cmyk(0.0, 1.0, 1.0, 0.0), [0.93, 0.11, 0.14], 0.08), "{:?}", cmyk(0.0, 1.0, 1.0, 0.0));
        // 8.6.5.4: Lab. White, black and a grey between; a red.
        let white = [0.9642, 1.0, 0.8249];
        assert!(near(lab(&white, 100.0, 0.0, 0.0), [1.0; 3], 0.02));
        assert!(near(lab(&white, 0.0, 0.0, 0.0), [0.0; 3], 0.02));
        assert!(near(lab(&white, 53.4, 0.0, 0.0), [0.5; 3], 0.02), "{:?}", lab(&white, 53.4, 0.0, 0.0));
        let red = lab(&white, 54.0, 81.0, 70.0);
        assert!(red[0] > 0.95 && red[1] < 0.2 && red[2] < 0.2, "{red:?}");
        // What a space starts with.
        assert_eq!((Space::Cmyk.initial(), Space::Rgb.initial(), Space::Gray.n()), (vec![0.0, 0.0, 0.0, 1.0], vec![0.0; 3], 1));
        // 8.6.6.3: a palette.
        let pal = Space::Indexed(vec![[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
        assert_eq!((pal.rgb(&[1.0]), pal.rgb(&[9.0]), pal.decode(4)), ([0.0, 0.0, 1.0], [0.0, 0.0, 1.0], vec![(0.0, 15.0)]));
    }
}
