//! Shadings (PDF 32000-1, 8.7.4) and the cells of tiling patterns (8.7.3).

use super::color::Space;
use super::file::File;
use super::function::Function;
use super::mesh::Mesh;
use super::object::{Dict, Obj};
use super::render::{Run, Tiling};
use crate::css::Color;
use crate::layout::Image;
use crate::vector::{Along, Mat, Ramp, Source, Spread, Tile};
use std::rc::Rc;

/// How many colours a shading is cut into along its length.
const STEPS: usize = 256;

pub(super) enum Shading {
    /// Along a line, or from one circle to another: colours at even steps, and whether it goes on past each end.
    Along(Along, Vec<Color>, (bool, bool)),
    /// Any colour at any point (type 1): worked out on a grid, with what leads from the grid to the shading's space.
    Grid(Rc<Image>, Mat),
    /// Triangles and patches (types 4 to 7).
    Mesh(Mesh),
}

/// One function of several outputs, or several of one (8.7.4.5.2).
fn functions(file: &File, o: &Obj) -> Option<Vec<Function>> {
    match file.resolve(o) {
        Obj::Array(list) => list.iter().take(32).map(|f| Function::load(file, f)).collect(),
        one => Some(vec![Function::load(file, &one)?]),
    }
}

fn eval(fs: &[Function], input: &[f32]) -> Vec<f32> {
    if let [one] = fs {
        return one.eval(input);
    }
    fs.iter().map(|f| f.eval(input).first().copied().unwrap_or(0.0)).collect()
}

fn colour(space: &Space, c: &[f32]) -> Color {
    let c = space.rgb(c);
    Color { r: (c[0] * 255.0 + 0.5) as u8, g: (c[1] * 255.0 + 0.5) as u8, b: (c[2] * 255.0 + 0.5) as u8, a: 255 }
}

impl Shading {
    pub fn load(file: &File, o: &Obj, spaces: Option<&Dict>) -> Option<Shading> {
        let o = file.resolve(o);
        let d = match &o {
            Obj::Dict(d) => &**d,
            Obj::Stream(s) => &s.dict,
            _ => return None,
        };
        let space = Space::load(file, d.get("ColorSpace")?, spaces).filter(|s| !matches!(**s, Space::Pattern(_)))?;
        let kind = file.at(d, "ShadingType").int()?;
        // A mesh may have its colours written out, without a function.
        let fs = match d.get("Function") {
            Some(f) => functions(file, f)?,
            None if kind >= 4 => Vec::new(),
            None => return None,
        };
        let domain = file.at(d, "Domain").nums();
        match kind {
            2 | 3 => {
                let (t0, t1) = if domain.len() >= 2 { (domain[0], domain[1]) } else { (0.0, 1.0) };
                let c = file.at(d, "Coords").nums();
                let along = match (kind, &c[..]) {
                    (2, &[x0, y0, x1, y1]) => Along::Line((x0, y0), (x1, y1)),
                    (3, &[x0, y0, r0, x1, y1, r1]) => Along::Circles((x0, y0), r0.max(0.0), (x1, y1), r1.max(0.0)),
                    _ => return None,
                };
                let colours = (0..=STEPS).map(|i| colour(&space, &eval(&fs, &[t0 + (t1 - t0) * i as f32 / STEPS as f32]))).collect();
                let extend = file.at(d, "Extend");
                let on = |i: usize| extend.array().and_then(|a| a.get(i)).and_then(|o| file.resolve(o).bool()).unwrap_or(false);
                Some(Shading::Along(along, colours, (on(0), on(1))))
            }
            1 => {
                let (x0, x1, y0, y1) = if domain.len() >= 4 { (domain[0], domain[1], domain[2], domain[3]) } else { (0.0, 1.0, 0.0, 1.0) };
                const SIDE: usize = 96;
                let mut rgba = Vec::with_capacity(SIDE * SIDE * 4);
                for j in 0..SIDE {
                    for i in 0..SIDE {
                        let c = colour(&space, &eval(&fs, &[x0 + (x1 - x0) * (i as f32 + 0.5) / SIDE as f32, y0 + (y1 - y0) * (j as f32 + 0.5) / SIDE as f32]));
                        rgba.extend([c.r, c.g, c.b, 255]);
                    }
                }
                let own = file.at(d, "Matrix").nums();
                let own = if own.len() == 6 { Mat { a: own[0], b: own[1], c: own[2], d: own[3], e: own[4], f: own[5] } } else { Mat::ID };
                let grid = Mat { a: (x1 - x0) / SIDE as f32, b: 0.0, c: 0.0, d: (y1 - y0) / SIDE as f32, e: x0, f: y0 };
                Some(Shading::Grid(Rc::new(Image::new(SIDE as u32, SIDE as u32, rgba)), own.then(&grid)))
            }
            4..=7 => {
                let data = file.stream_bytes(o.stream()?);
                if fs.is_empty() {
                    return Mesh::load(file, d, &data, kind, space.n(), &|c| space.rgb(c), None).map(Shading::Mesh);
                }
                let decode = file.at(d, "Decode").nums();
                let (t0, t1) = (*decode.get(4)?, *decode.get(5)?);
                let table = (0..=STEPS).map(|i| space.rgb(&eval(&fs, &[t0 + (t1 - t0) * i as f32 / STEPS as f32]))).collect();
                Mesh::load(file, d, &data, kind, 1, &|c| [c[0], 0.0, 0.0], Some((t0, t1, table))).map(Shading::Mesh)
            }
            _ => None,
        }
    }

    /// The shading as something to take colours from, given what leads from its space to the
    /// surface, and the size of that.
    pub fn source(&self, m: &Mat, (w, h): (usize, usize)) -> Option<Source> {
        match self {
            Shading::Along(along, colours, extend) => {
                let n = colours.len() - 1;
                let mut stops: Vec<(f32, Color)> = Vec::with_capacity(n + 3);
                // Where it does not go on past an end, nothing is painted there.
                if !extend.0 {
                    stops.push((-1e-4, Color { a: 0, ..colours[0] }));
                }
                stops.extend(colours.iter().enumerate().map(|(i, c)| (i as f32 / n as f32, *c)));
                if !extend.1 {
                    stops.push((1.0 + 1e-4, Color { a: 0, ..colours[n] }));
                }
                Some(Source::Ramp(Ramp { along: along.clone(), stops, spread: Spread::Pad, back: m.inverse()? }))
            }
            Shading::Mesh(mesh) => mesh.source(m, w, h),
            Shading::Grid(img, own) => Tile::new(img.clone(), m.then(own), (false, false), true).map(Source::Tile),
        }
    }
}

/// One cell of a tiling pattern, drawn once at the size it has on the surface, to be laid side by side.
pub(super) fn cell(run: &mut Run, t: &Tiling, flat: [f32; 3]) -> Option<Tile> {
    let file = &run.doc.file;
    let d = &t.stream.dict;
    let [x0, y0, x1, y1] = file.at(d, "BBox").nums()[..] else { return None };
    let (x0, y0) = (x0.min(x1), y0.min(y1));
    let (xs, ys) = (file.at(d, "XStep").num()?.abs(), file.at(d, "YStep").num()?.abs());
    if !(xs > 1e-6 && ys > 1e-6 && xs.is_finite() && ys.is_finite()) {
        return None;
    }
    let m = t.matrix;
    let (w, h) = (((xs * m.a.hypot(m.b)).ceil() as usize).clamp(1, 2048), ((ys * m.c.hypot(m.d)).ceil() as usize).clamp(1, 2048));
    // The cell's own space to its pixels, and those pixels to the surface.
    let inner = Mat::stretch(w as f32 / xs, h as f32 / ys).then(&Mat::shift(-x0, -y0));
    let outer = m.then(&Mat::shift(x0, y0)).then(&Mat::stretch(xs / w as f32, ys / h as f32));
    let state = run.fresh(inner, w, h);
    let stream = t.stream.clone();
    let coloured = t.coloured;
    let made = run.aside(w, h, state, |run| {
        run.base = inner;
        if !coloured {
            run.flat(flat);
        }
        run.piece(&stream);
    })?;
    let straight = (m.b.abs() < 1e-4 && m.c.abs() < 1e-4) || (m.a.abs() < 1e-4 && m.d.abs() < 1e-4);
    Tile::new(Rc::new(Image::new(w as u32, h as u32, made.px)), outer, (true, true), !straight)
}
