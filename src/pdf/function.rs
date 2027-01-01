//! Functions (PDF 32000-1, 7.10): sampled (type 0), exponential (2), stitching (3) and the
//! PostScript calculator (4). Colour spaces and shadings are described with them.

use super::file::File;
use super::object::{Lexer, Obj, Tok};

type Pairs = Vec<(f32, f32)>;

pub enum Function {
    Sampled { domain: Pairs, range: Pairs, size: Vec<usize>, encode: Pairs, decode: Pairs, samples: Vec<f32>, n: usize },
    Exp { domain: Pairs, range: Pairs, c0: Vec<f32>, c1: Vec<f32>, n: f32 },
    Stitch { domain: Pairs, range: Pairs, parts: Vec<Function>, bounds: Vec<f32>, encode: Pairs },
    Calc { domain: Pairs, range: Pairs, code: Vec<Ps> },
    /// What comes in goes out.
    Same,
}

/// A step of a calculator function.
#[derive(Debug, Clone, PartialEq)]
pub enum Ps {
    Num(f64),
    Op(&'static str),
    /// A procedure, for `if` and `ifelse`.
    Block(Vec<Ps>),
}

const OPS: [&str; 42] = [
    "abs", "add", "atan", "ceiling", "cos", "cvi", "cvr", "div", "exp", "floor", "idiv", "ln", "log", "mod", "mul", "neg", "round", "sin", "sqrt", "sub", "truncate", "and", "bitshift", "eq", "false", "ge", "gt",
    "le", "lt", "ne", "not", "or", "true", "xor", "if", "ifelse", "copy", "dup", "exch", "index", "pop", "roll",
];

fn pairs(v: &[f32]) -> Pairs {
    v.chunks_exact(2).map(|p| (p[0], p[1])).collect()
}

fn clip(v: f32, (lo, hi): (f32, f32)) -> f32 {
    if v.is_nan() { lo } else { v.max(lo.min(hi)).min(hi.max(lo)) }
}

fn interpolate(x: f32, (x0, x1): (f32, f32), (y0, y1): (f32, f32)) -> f32 {
    if x1 == x0 { y0 } else { y0 + (x - x0) * (y1 - y0) / (x1 - x0) }
}

impl Function {
    pub fn load(file: &File, o: &Obj) -> Option<Function> {
        Function::load_at(file, o, 0)
    }

    fn load_at(file: &File, o: &Obj, depth: usize) -> Option<Function> {
        let o = file.resolve(o);
        if o.name() == Some("Identity") {
            return Some(Function::Same);
        }
        let d = o.dict()?;
        let nums = |k: &str| file.at(d, k).array().map(|a| a.iter().map(|o| file.resolve(o).num().unwrap_or(0.0)).collect::<Vec<f32>>()).unwrap_or_default();
        let domain = pairs(&nums("Domain"));
        let range = pairs(&nums("Range"));
        if domain.is_empty() || domain.len() > 32 || range.len() > 32 {
            return None;
        }
        match file.at(d, "FunctionType").int()? {
            0 => {
                let s = o.stream()?;
                let size: Vec<usize> = nums("Size").iter().map(|&v| (v as usize).max(1)).collect();
                let bps = file.at(d, "BitsPerSample").int()?.clamp(1, 32) as usize;
                let (m, n) = (domain.len(), range.len());
                let total = size.iter().try_fold(n, |acc, &s| acc.checked_mul(s))?;
                if size.len() != m || n == 0 || m > 6 || total > 1 << 24 {
                    return None;
                }
                let data = file.stream_bytes(s);
                // Samples of any width up to 32 bits, most significant bit first, brought to 0..1.
                let top = ((1u64 << bps) - 1) as f32;
                let mut samples = Vec::with_capacity(total);
                let (mut acc, mut have, mut bytes) = (0u64, 0usize, data.iter());
                while samples.len() < total {
                    while have < bps {
                        acc = acc << 8 | bytes.next().copied().unwrap_or(0) as u64;
                        have += 8;
                    }
                    have -= bps;
                    samples.push(((acc >> have) & ((1u64 << bps) - 1)) as f32 / top);
                }
                let encode = match nums("Encode") {
                    e if e.len() >= 2 * m => pairs(&e),
                    _ => size.iter().map(|&s| (0.0, (s - 1) as f32)).collect(),
                };
                let decode = match nums("Decode") {
                    e if e.len() >= 2 * n => pairs(&e),
                    _ => range.clone(),
                };
                Some(Function::Sampled { domain, range, size, encode, decode, samples, n })
            }
            2 => {
                let (mut c0, mut c1) = (nums("C0"), nums("C1"));
                if c0.is_empty() {
                    c0 = vec![0.0];
                }
                if c1.is_empty() {
                    c1 = vec![1.0];
                }
                if c0.len() > 32 || c1.len() != c0.len() {
                    return None;
                }
                Some(Function::Exp { domain, range, c0, c1, n: file.at(d, "N").num().unwrap_or(1.0) })
            }
            3 => {
                if depth > 8 {
                    return None;
                }
                let list = file.at(d, "Functions");
                let parts: Vec<Function> = list.array()?.iter().take(4096).map(|f| Function::load_at(file, f, depth + 1)).collect::<Option<_>>()?;
                let bounds = nums("Bounds");
                let encode = pairs(&nums("Encode"));
                if parts.is_empty() || bounds.len() + 1 != parts.len() || encode.len() < parts.len() {
                    return None;
                }
                Some(Function::Stitch { domain, range, parts, bounds, encode })
            }
            4 => {
                let data = file.stream_bytes(o.stream()?);
                let mut lx = Lexer::new(&data, 0, false);
                lx.skip_space();
                if !matches!(lx.next(), Tok::Op(b"{")) {
                    return None;
                }
                let code = block(&mut lx, 0)?;
                Some(Function::Calc { domain, range, code })
            }
            _ => None,
        }
    }

    /// How many numbers it gives, if it says.
    pub fn outputs(&self) -> Option<usize> {
        match self {
            Function::Sampled { n, .. } => Some(*n),
            Function::Exp { c0, .. } => Some(c0.len()),
            Function::Stitch { parts, range, .. } => if range.is_empty() { parts[0].outputs() } else { Some(range.len()) },
            Function::Calc { range, .. } => Some(range.len()),
            Function::Same => None,
        }
    }

    pub fn eval(&self, input: &[f32]) -> Vec<f32> {
        match self {
            Function::Same => input.to_vec(),
            Function::Exp { domain, range, c0, c1, n } => {
                let x = clip(input.first().copied().unwrap_or(0.0), domain[0]);
                let k = if *n == 1.0 { x } else { x.powf(*n) };
                let k = if k.is_finite() { k } else { 0.0 };
                c0.iter().zip(c1).enumerate().map(|(i, (a, b))| range.get(i).map_or(a + k * (b - a), |r| clip(a + k * (b - a), *r))).collect()
            }
            Function::Stitch { domain, range, parts, bounds, encode } => {
                let x = clip(input.first().copied().unwrap_or(0.0), domain[0]);
                let k = bounds.iter().position(|&b| x < b).unwrap_or(parts.len() - 1);
                let lo = if k == 0 { domain[0].0 } else { bounds[k - 1] };
                let hi = if k == bounds.len() { domain[0].1 } else { bounds[k] };
                let mut out = parts[k].eval(&[interpolate(x, (lo, hi), encode[k])]);
                for (v, r) in out.iter_mut().zip(range) {
                    *v = clip(*v, *r);
                }
                out
            }
            Function::Sampled { domain, range, size, encode, decode, samples, n } => {
                let m = size.len();
                // Where between the samples the input falls, along each of its dimensions.
                let mut at = [(0usize, 0usize, 0f32); 6];
                for i in 0..m {
                    let x = clip(input.get(i).copied().unwrap_or(0.0), domain[i]);
                    let e = interpolate(x, domain[i], encode[i]).clamp(0.0, (size[i] - 1) as f32);
                    let e = if e.is_nan() { 0.0 } else { e };
                    let lo = (e.floor() as usize).min(size[i] - 1);
                    at[i] = (lo, (lo + 1).min(size[i] - 1), e - lo as f32);
                }
                let mut out = vec![0.0; *n];
                // Every corner of the cell around the point, weighed by how near it is.
                for corner in 0..1usize << m {
                    let (mut index, mut stride, mut weight) = (0, 1, 1.0);
                    for (i, a) in at.iter().enumerate().take(m) {
                        let high = corner >> i & 1 == 1;
                        index += if high { a.1 } else { a.0 } * stride;
                        weight *= if high { a.2 } else { 1.0 - a.2 };
                        stride *= size[i];
                    }
                    if weight > 0.0 {
                        for (j, o) in out.iter_mut().enumerate() {
                            *o += weight * samples.get(index * n + j).copied().unwrap_or(0.0);
                        }
                    }
                }
                for (j, o) in out.iter_mut().enumerate() {
                    *o = clip(interpolate(*o, (0.0, 1.0), decode[j]), range[j]);
                }
                out
            }
            Function::Calc { domain, range, code } => {
                let mut stack: Vec<f64> = input.iter().zip(domain).map(|(v, d)| clip(*v, *d) as f64).collect();
                let mut steps = 0;
                run(code, &mut stack, &mut steps);
                let n = range.len();
                let from = stack.len().saturating_sub(n);
                let mut out: Vec<f32> = stack[from..].iter().map(|v| *v as f32).collect();
                out.resize(n, 0.0);
                for (v, r) in out.iter_mut().zip(range) {
                    *v = clip(*v, *r);
                }
                out
            }
        }
    }
}

fn block(lx: &mut Lexer, depth: usize) -> Option<Vec<Ps>> {
    let mut out = Vec::new();
    loop {
        match lx.next() {
            Tok::Obj(o) => out.push(Ps::Num(match o {
                Obj::Int(i) => i as f64,
                Obj::Real(r) => r,
                Obj::Bool(b) => b as u8 as f64,
                _ => return None,
            })),
            Tok::Op(b"{") if depth < 32 => out.push(Ps::Block(block(lx, depth + 1)?)),
            Tok::Op(b"}") => return Some(out),
            Tok::Op(w) => out.push(Ps::Op(OPS.iter().find(|o| o.as_bytes() == w).copied()?)),
            Tok::End => return None,
        }
        if out.len() > 1 << 16 {
            return None;
        }
    }
}

/// Run calculator code on a stack. Truth is 1 and falsehood 0. Whatever is asked of an empty
/// stack is asked of noughts.
fn run(code: &[Ps], st: &mut Vec<f64>, steps: &mut usize) {
    let mut i = 0;
    while i < code.len() {
        *steps += 1;
        if *steps > 1 << 20 || st.len() > 512 {
            return;
        }
        let step = &code[i];
        i += 1;
        let op = match step {
            Ps::Num(n) => {
                st.push(*n);
                continue;
            }
            // A procedure is run by the `if` or `ifelse` after it.
            Ps::Block(_) => continue,
            Ps::Op(op) => *op,
        };
        let mut pop = || st.pop().unwrap_or(0.0);
        let truth = |b: bool| b as u8 as f64;
        match op {
            "if" => {
                let c = pop();
                if let (true, Some(Ps::Block(b))) = (c != 0.0, i.checked_sub(2).and_then(|k| code.get(k))) {
                    run(b, st, steps);
                }
            }
            "ifelse" => {
                let c = pop();
                let pick = if c != 0.0 { 3 } else { 2 };
                if let Some(Ps::Block(b)) = i.checked_sub(pick).and_then(|k| code.get(k)) {
                    run(b, st, steps);
                }
            }
            "true" => st.push(1.0),
            "false" => st.push(0.0),
            "pop" => {
                pop();
            }
            "dup" => {
                let a = pop();
                st.extend([a, a]);
            }
            "exch" => {
                let (b, a) = (pop(), pop());
                st.extend([b, a]);
            }
            "copy" => {
                let n = (pop().max(0.0) as usize).min(st.len());
                st.extend_from_within(st.len() - n..);
            }
            "index" => {
                let n = pop().max(0.0) as usize;
                st.push(st.len().checked_sub(n + 1).map_or(0.0, |k| st[k]));
            }
            "roll" => {
                let (j, n) = (pop() as i64, pop().max(0.0) as usize);
                if n > 0 && n <= st.len() {
                    let from = st.len() - n;
                    st[from..].rotate_right(j.rem_euclid(n as i64) as usize);
                }
            }
            "abs" | "neg" | "ceiling" | "floor" | "round" | "truncate" | "sqrt" | "sin" | "cos" | "ln" | "log" | "cvi" | "cvr" | "not" => {
                let a = pop();
                st.push(match op {
                    "abs" => a.abs(),
                    "neg" => -a,
                    "ceiling" => a.ceil(),
                    "floor" => a.floor(),
                    "round" => (a + 0.5).floor(),
                    "truncate" | "cvi" => a.trunc(),
                    "sqrt" => a.max(0.0).sqrt(),
                    "sin" => a.to_radians().sin(),
                    "cos" => a.to_radians().cos(),
                    "ln" => a.ln(),
                    "log" => a.log10(),
                    // Of a truth value its opposite; of a number its bits turned over.
                    "not" => if a == 0.0 || a == 1.0 { truth(a == 0.0) } else { !(a as i64) as f64 },
                    _ => a,
                });
            }
            _ => {
                let (b, a) = (pop(), pop());
                st.push(match op {
                    "add" => a + b,
                    "sub" => a - b,
                    "mul" => a * b,
                    "div" => if b == 0.0 { 0.0 } else { a / b },
                    "idiv" => if b.trunc() == 0.0 { 0.0 } else { (a.trunc() / b.trunc()).trunc() },
                    "mod" => if b.trunc() == 0.0 { 0.0 } else { a.trunc() % b.trunc() },
                    "exp" => a.powf(b),
                    "atan" => a.atan2(b).to_degrees().rem_euclid(360.0),
                    "eq" => truth(a == b),
                    "ne" => truth(a != b),
                    "gt" => truth(a > b),
                    "ge" => truth(a >= b),
                    "lt" => truth(a < b),
                    "le" => truth(a <= b),
                    "and" => ((a as i64) & (b as i64)) as f64,
                    "or" => ((a as i64) | (b as i64)) as f64,
                    "xor" => ((a as i64) ^ (b as i64)) as f64,
                    "bitshift" => {
                        let s = (b as i64).clamp(-63, 63);
                        (if s >= 0 { (a as i64) << s } else { (a as i64) >> -s }) as f64
                    }
                    _ => 0.0,
                });
            }
        }
        let last = st.last_mut();
        if let Some(v) = last.filter(|v| !v.is_finite()) {
            *v = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calc(src: &str, input: &[f32], n: usize) -> Vec<f32> {
        let mut lx = Lexer::new(src.as_bytes(), 0, false);
        assert_eq!(lx.next(), Tok::Op(b"{"));
        let code = block(&mut lx, 0).unwrap();
        Function::Calc { domain: vec![(-100.0, 100.0); input.len()], range: vec![(-1000.0, 1000.0); n], code }.eval(input)
    }

    #[test]
    fn the_calculator_does_its_sums() {
        // 7.10.5: arithmetic, comparisons, the stack, and what is done only if something holds.
        assert_eq!(calc("{ 2 mul 1 add }", &[3.0], 1), [7.0]);
        assert_eq!(calc("{ dup 0 lt { neg } if }", &[-4.0], 1), [4.0]);
        assert_eq!(calc("{ 0.5 gt { 1 } { 0 } ifelse }", &[0.7], 1), [1.0]);
        assert_eq!(calc("{ 0.5 gt { 1 } { 0 } ifelse }", &[0.2], 1), [0.0]);
        assert_eq!(calc("{ exch }", &[1.0, 2.0], 2), [2.0, 1.0]);
        assert_eq!(calc("{ 3 1 roll }", &[1.0, 2.0, 3.0], 3), [3.0, 1.0, 2.0]);
        assert_eq!(calc("{ 3 -1 roll }", &[1.0, 2.0, 3.0], 3), [2.0, 3.0, 1.0]);
        assert_eq!(calc("{ 1 index }", &[5.0, 6.0], 3), [5.0, 6.0, 5.0]);
        assert_eq!(calc("{ 2 copy add }", &[5.0, 6.0], 3), [5.0, 6.0, 11.0]);
        assert_eq!(calc("{ 7 2 idiv 7 2 mod 2 3 exp }", &[], 3), [3.0, 1.0, 8.0]);
        assert_eq!(calc("{ 90 sin 0 cos 0 1 atan 9 sqrt }", &[], 4), [1.0, 1.0, 0.0, 3.0]);
        assert_eq!(calc("{ 5 3 and 5 3 or 5 3 xor true not 1 3 bitshift }", &[], 5), [1.0, 7.0, 6.0, 0.0, 8.0]);
        assert_eq!(calc("{ 2.5 round -2.5 round 2.7 truncate 2.2 ceiling -2.2 floor }", &[], 5), [3.0, -2.0, 2.0, 3.0, -3.0]);
        // The tint transform a writer of spot colours makes: one number in, cyan, magenta, yellow and black out.
        assert_eq!(calc("{ dup 0.5 mul exch dup 0.2 mul exch 0 mul 0 }", &[1.0], 4), [0.5, 0.2, 0.0, 0.0]);
        // Asked of nothing, dividing by nothing: numbers still, and an end.
        assert_eq!(calc("{ add 1 0 div pop pop pop exch }", &[], 1), [0.0]);
        assert!(block(&mut Lexer::new(b"{ 1 2 nonsense }", 1, false), 0).is_none());
        assert!(block(&mut Lexer::new(b"{ 1 2", 1, false), 0).is_none());
    }

    #[test]
    fn the_other_kinds_go_between_what_they_are_given() {
        // 7.10.3: exponential interpolation between C0 and C1.
        let f = Function::Exp { domain: vec![(0.0, 1.0)], range: vec![], c0: vec![1.0, 0.0], c1: vec![0.0, 0.5], n: 1.0 };
        assert_eq!((f.eval(&[0.0]), f.eval(&[0.5]), f.eval(&[2.0])), (vec![1.0, 0.0], vec![0.5, 0.25], vec![0.0, 0.5]));
        let sq = Function::Exp { domain: vec![(0.0, 1.0)], range: vec![], c0: vec![0.0], c1: vec![1.0], n: 2.0 };
        assert_eq!(sq.eval(&[0.5]), [0.25]);
        // 7.10.4: two of them stitched at a half, the second run backwards.
        let two = Function::Stitch {
            domain: vec![(0.0, 1.0)],
            range: vec![],
            parts: vec![Function::Exp { domain: vec![(0.0, 1.0)], range: vec![], c0: vec![0.0], c1: vec![1.0], n: 1.0 }, Function::Exp { domain: vec![(0.0, 1.0)], range: vec![], c0: vec![0.0], c1: vec![1.0], n: 1.0 }],
            bounds: vec![0.5],
            encode: vec![(0.0, 1.0), (1.0, 0.0)],
        };
        assert_eq!((two.eval(&[0.25]), two.eval(&[0.5]), two.eval(&[0.75]), two.eval(&[1.0])), (vec![0.5], vec![1.0], vec![0.5], vec![0.0]));
        // 7.10.2: samples, with what lies between them found on the line from one to the next.
        let s = Function::Sampled { domain: vec![(0.0, 1.0)], range: vec![(0.0, 1.0)], size: vec![3], encode: vec![(0.0, 2.0)], decode: vec![(0.0, 1.0)], samples: vec![0.0, 1.0, 0.5], n: 1 };
        assert_eq!((s.eval(&[0.0]), s.eval(&[0.25]), s.eval(&[0.5]), s.eval(&[0.75]), s.eval(&[9.0])), (vec![0.0], vec![0.5], vec![1.0], vec![0.75], vec![0.5]));
        // Two numbers in: a square of four samples.
        let sq = Function::Sampled { domain: vec![(0.0, 1.0); 2], range: vec![(0.0, 1.0)], size: vec![2, 2], encode: vec![(0.0, 1.0); 2], decode: vec![(0.0, 1.0)], samples: vec![0.0, 1.0, 1.0, 0.0], n: 1 };
        assert_eq!((sq.eval(&[0.0, 0.0]), sq.eval(&[1.0, 0.0]), sq.eval(&[0.5, 0.5]), sq.eval(&[1.0, 1.0])), (vec![0.0], vec![1.0], vec![0.5], vec![0.0]));
    }

    #[test]
    fn functions_are_read_as_files_have_them() {
        use crate::pdf::doc::tests::{build, stream};
        let o = |s: &str| s.as_bytes().to_vec();
        let calc = |range: &str, code: &str| stream(&format!("/FunctionType 4 /Domain [-10 10 -10 10] /Range [{range}]"), code.as_bytes());
        let objects = [
            o("<< /Type /Catalog >>"),
            // Three samples of two bits and two colours: 0 3, 1 2, 3 0.
            stream("/FunctionType 0 /Domain [0 2] /Range [0 1 0 1] /Size [3] /BitsPerSample 2", &[0b0011_0110, 0b1100_0000]),
            stream("/FunctionType 0 /Domain [0 1] /Range [0 9] /Size [2] /BitsPerSample 8 /Encode [1 0] /Decode [0 6]", &[0, 255]),
            o("<< /FunctionType 2 /Domain [0 1] /N 2 >>"),
            o("<< /FunctionType 3 /Domain [0 1] /Range [0 0.5] /Functions [4 0 R 3 0 R] /Bounds [0.5] /Encode [0 1 0 1] >>"),
            calc("-100 100 -100 100", "{ 2 copy add 3 1 roll sub }"),
            calc("0 1", "{ gt { true } { false 0.25 add } ifelse }"),
            // What is no function, or not all there.
            calc("0 1", "gt"),
            calc("0 1", "{ nonsense }"),
            calc("0 1", "{ { 1 }"),
            calc("0 1", "{ (text) }"),
            o("<< /FunctionType 2 /Domain [0 1] /C0 [0 0] /C1 [1] >>"),
            o("<< /FunctionType 2 >>"),
            o("<< /FunctionType 1 /Domain [0 1] >>"),
            o("<< /FunctionType 3 /Domain [0 1] /Functions [4 0 R] /Bounds [0.5] /Encode [0 1] >>"),
            o("<< /FunctionType 3 /Domain [0 1] /Functions [16 0 R] /Bounds [] /Encode [0 1] >>"),
            stream("/FunctionType 0 /Domain [0 1] /Range [0 1] /Size [2 2] /BitsPerSample 8", &[0, 255]),
            stream("/FunctionType 0 /Domain [0 1] /Range [0 1] /Size [99999999] /BitsPerSample 8", &[0, 255]),
            o("/Identity"),
        ];
        let file = File::open(build(&objects)).unwrap();
        let of = |n: u32| Function::load(&file, &file.get(n));
        let near = |n: u32, input: &[f32], want: &[f32]| {
            let f = of(n).unwrap();
            let got = f.eval(input);
            assert!(got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5), "{n} of {input:?}: {got:?}, not {want:?}");
            assert_eq!(f.outputs().unwrap_or(want.len()), want.len());
        };
        near(2, &[0.0], &[0.0, 1.0]);
        near(2, &[1.0], &[1.0 / 3.0, 2.0 / 3.0]);
        near(2, &[1.5], &[2.0 / 3.0, 1.0 / 3.0]);
        near(2, &[7.0], &[1.0, 0.0]);
        near(3, &[0.25], &[4.5]);
        near(4, &[0.5], &[0.25]);
        // The first half is the square of twice as much, held to a half; the second runs backwards.
        near(5, &[0.25], &[0.25]);
        near(5, &[0.45], &[0.5]);
        near(5, &[1.0], &[0.0]);
        near(6, &[5.0, 3.0], &[8.0, 2.0]);
        near(7, &[1.0, 0.0], &[1.0]);
        near(7, &[0.0, 1.0], &[0.25]);
        near(19, &[0.3, 0.4], &[0.3, 0.4]);
        for n in 8..=18 {
            assert!(of(n).is_none(), "{n}");
        }
    }

    #[test]
    fn the_calculator_knows_all_its_words() {
        let calc = |code: &str| {
            let mut lx = Lexer::new(code.as_bytes(), 0, false);
            let code = block(&mut lx, 0).unwrap();
            let mut st = Vec::new();
            run(&code, &mut st, &mut 0);
            st
        };
        for (code, want) in [
            ("-2.5 abs 2 neg }", vec![2.5, -2.0]),
            ("1.2 ceiling 1.8 floor 2.5 round -1.7 truncate 9 sqrt 3.9 cvi 3 cvr }", vec![2.0, 1.0, 3.0, -1.0, 3.0, 3.0, 3.0]),
            ("90 sin 0 cos 1 ln 100 log true not 5 not }", vec![1.0, 1.0, 0.0, 2.0, 0.0, -6.0]),
            ("7 2 idiv 7 0 idiv -7 3 mod 7 0 mod 1 0 div 6 4 div 2 5 exp }", vec![3.0, 0.0, -1.0, 0.0, 0.0, 1.5, 32.0]),
            ("-1 0 atan 1 1 eq 1 1 ne 2 1 ge 1 2 lt 2 2 le }", vec![270.0, 1.0, 0.0, 1.0, 1.0, 1.0]),
            ("12 10 and 12 10 or 12 10 xor 1 4 bitshift 16 -4 bitshift 3 4 mul }", vec![8.0, 14.0, 6.0, 16.0, 1.0, 12.0]),
            ("1 2 3 pop dup exch 1 index 9 index }", vec![1.0, 2.0, 2.0, 2.0, 0.0]),
            ("1 { 5 } if 0 { 6 } if -1 ln }", vec![5.0, 0.0]),
            ("1 2 3 3 -1 roll 2 copy 9 1 roll }", vec![2.0, 3.0, 1.0, 3.0, 1.0]),
        ] {
            let got = calc(code);
            assert!(got.len() == want.len() && got.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-9), "{code}: {got:?}");
        }
    }
}
