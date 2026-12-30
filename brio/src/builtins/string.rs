//! String.

use crate::atoms::*;
use crate::builtins::iterator::IterData;
use crate::number;
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;
use std::cmp::Ordering;

fn this_text(vm: &mut Vm, this: Value, name: &str) -> Res<Gc<Str>> {
    if this.is_str() {
        return Ok(this.as_str());
    }
    if this.is_nullish() {
        return vm.type_err(&format!("String.prototype.{name} called on null or undefined"));
    }
    vm.to_str(this)
}
fn this_string(vm: &mut Vm, v: Value) -> Res {
    if v.is_str() {
        return Ok(v);
    }
    match v.to_obj().filter(|o| o.class == Class::String).and_then(|o| o.prim()) {
        Some(s) => Ok(s),
        None => vm.incompatible("String.prototype.toString", v),
    }
}
/// What is looked for must not be a regular expression.
fn plain(vm: &mut Vm, v: Value, name: &str) -> Res<Gc<Str>> {
    if vm.is_regexp(v)? {
        return vm.type_err(&format!("First argument to String.prototype.{name} must not be a regular expression"));
    }
    vm.to_str(v)
}

/// Text in another case, half pairs left as they are.
pub fn recase(c: Chars, upper: bool) -> Vec<u16> {
    let u = c.units();
    let mut out = Vec::with_capacity(u.len());
    let mut rest = &u[..];
    while !rest.is_empty() {
        let bad = {
            let mut n = 0;
            let mut hit = None;
            for r in char::decode_utf16(rest.iter().copied()) {
                match r {
                    Ok(c) => n += c.len_utf16(),
                    Err(_) => {
                        hit = Some(n);
                        break;
                    }
                }
            }
            hit
        };
        let good = bad.unwrap_or(rest.len());
        let s = String::from_utf16_lossy(&rest[..good]);
        out.extend(if upper { s.to_uppercase() } else { s.to_lowercase() }.encode_utf16());
        if bad.is_some() {
            out.push(rest[good]);
        }
        rest = &rest[(good + bad.is_some() as usize).min(rest.len())..];
    }
    out
}

impl Vm {
    /// What `$1` and the like stand for in a replacement.
    #[allow(clippy::too_many_arguments)]
    pub fn substitute(&mut self, out: &mut Joined, with: Chars, s: Chars, at: usize, found: Chars, groups: &[Value], named: Value) -> Res<()> {
        let mut i = 0;
        let n = with.len();
        while i < n {
            let c = with.at(i);
            if c != 36 || i + 1 >= n {
                out.push(c);
                i += 1;
                continue;
            }
            let d = with.at(i + 1);
            match d {
                36 => out.push(36),
                38 => out.chars(found),
                96 => out.chars(s.slice(0, at)),
                39 => out.chars(s.slice((at + found.len()).min(s.len()), s.len())),
                48..=57 => {
                    let one = (d - 48) as usize;
                    let two = if i + 2 < n && (48..58).contains(&with.at(i + 2)) { one * 10 + (with.at(i + 2) - 48) as usize } else { 0 };
                    let g = if two >= 1 && two <= groups.len() { (two, 1) } else { (one, 0) };
                    if g.0 >= 1 && g.0 <= groups.len() {
                        let v = groups[g.0 - 1];
                        if !v.is_undef() {
                            out.chars(self.to_str(v)?.chars());
                        }
                        i += g.1;
                    } else {
                        out.chars(Chars::Two(&[36, d]));
                    }
                }
                60 if !named.is_undef() => match (i + 2..n).find(|&j| with.at(j) == 62) {
                    Some(j) => {
                        let k = self.core.intern(&with.slice(i + 2, j).units());
                        let v = self.get_v(named, k)?;
                        if !v.is_undef() {
                            out.chars(self.to_str(v)?.chars());
                        }
                        i = j - 1;
                    }
                    None => out.chars(Chars::Two(&[36, d])),
                },
                _ => out.chars(Chars::Two(&[36, d])),
            }
            i += 2;
        }
        Ok(())
    }
    pub fn is_regexp(&mut self, v: Value) -> Res<bool> {
        let Some(o) = v.to_obj() else { return Ok(false) };
        let m = self.get(o, sym::MATCH)?;
        Ok(if m.is_undef() { o.class == Class::RegExp } else { self.truthy(m) })
    }
}

/// What counts when text is put in order for people.
#[derive(Clone, Copy)]
pub struct Manner {
    /// Runs of digits are ordered as the numbers they are.
    pub numeric: bool,
    pub accents: bool,
    pub case: bool,
}

/// How each ASCII character sorts: its kind, then the character without its case.
const KEYS: [u16; 128] = {
    let mut keys = [0u16; 128];
    let mut i = 0;
    while i < 128 {
        let c = i as u8;
        let kind = match c {
            9..=13 | b' ' => 0,
            b'0'..=b'9' => 3,
            b'a'..=b'z' | b'A'..=b'Z' => 4,
            b'_' | b'-' => 1,
            _ => 2,
        };
        keys[i] = kind << 8 | c.to_ascii_lowercase() as u16;
        i += 1;
    }
    keys
};

/// Order for people: letters first, then accents, then case.
pub fn compare(x: Chars, y: Chars, how: Manner) -> Ordering {
    if let (Chars::One(a), Chars::One(b)) = (x, y) {
        if a.is_ascii() && b.is_ascii() {
            return compare_ascii(a, b, how);
        }
    }
    let split = |c: Chars| -> (Vec<(u8, char)>, Vec<char>, Vec<bool>) {
        let n = crate::normal::normalize(&c.units(), false, false);
        let (mut base, mut marks, mut upper) = (Vec::new(), Vec::new(), Vec::new());
        let mut run: Option<usize> = None;
        for c in char::decode_utf16(n).map(|c| c.unwrap_or('\u{fffd}')) {
            if ('\u{300}'..='\u{36f}').contains(&c) {
                if how.accents {
                    marks.push(c);
                }
                continue;
            }
            // A number is ordered by how many digits it has, and then by those.
            if how.numeric && c.is_ascii_digit() {
                let at = *run.get_or_insert_with(|| {
                    base.push((3, '\0'));
                    base.len() - 1
                });
                if c != '0' || base.len() > at + 1 {
                    base.push((3, c));
                    base[at].1 = char::from_u32((base.len() - 1 - at) as u32).unwrap_or(char::MAX);
                }
                continue;
            }
            run = None;
            let kind = if c.is_whitespace() { 0 } else if c.is_numeric() { 3 } else if c.is_alphabetic() { 4 } else if c == '_' || c == '-' { 1 } else { 2 };
            base.push((kind, c.to_lowercase().next().unwrap_or(c)));
            if how.accents {
                marks.push('\0');
            }
            if how.case {
                upper.push(c.is_uppercase());
            }
        }
        (base, marks, upper)
    };
    split(x).cmp(&split(y))
}

fn compare_ascii(a: &[u8], b: &[u8], how: Manner) -> Ordering {
    let (mut i, mut j) = (0, 0);
    let mut case = Ordering::Equal;
    while i < a.len() && j < b.len() {
        let (c, d) = (a[i], b[j]);
        if how.numeric && c.is_ascii_digit() && d.is_ascii_digit() {
            let run = |s: &[u8], mut at: usize| {
                while at < s.len() && s[at] == b'0' {
                    at += 1;
                }
                let from = at;
                while at < s.len() && s[at].is_ascii_digit() {
                    at += 1;
                }
                (from, at)
            };
            let (r, q) = (run(a, i), run(b, j));
            let o = (r.1 - r.0).cmp(&(q.1 - q.0)).then_with(|| a[r.0..r.1].cmp(&b[q.0..q.1]));
            if o != Ordering::Equal {
                return o;
            }
            (i, j) = (r.1, q.1);
            continue;
        }
        if c != d {
            let o = KEYS[c as usize].cmp(&KEYS[d as usize]);
            if o != Ordering::Equal {
                return o;
            }
            if case == Ordering::Equal {
                case = c.is_ascii_uppercase().cmp(&d.is_ascii_uppercase());
            }
        }
        (i, j) = (i + 1, j + 1);
    }
    let rest = (a.len() - i).cmp(&(b.len() - j));
    if rest == Ordering::Equal && how.case { case } else { rest }
}

fn pad(vm: &mut Vm, this: Value, args: Args, start: bool) -> Res {
    let s = this_text(vm, this, if start { "padStart" } else { "padEnd" })?;
    let n = vm.to_length(args.get(0))?;
    let fill = if args.get(1).is_undef() { vec![32] } else { vm.to_str(args.get(1))?.chars().units() };
    let len = s.len();
    if n <= len as f64 || fill.is_empty() {
        return Ok(Value::str(s));
    }
    if n > (1 << 29) as f64 {
        return vm.range_err("Invalid string length");
    }
    let add: Vec<u16> = fill.iter().copied().cycle().take(n as usize - len).collect();
    let p = vm.ustr(&add).as_str();
    if start { vm.concat(p, s) } else { vm.concat(s, p) }
}

/// Replace a piece of text found by itself, once or everywhere.
fn replace(vm: &mut Vm, this: Value, args: Args, all: bool) -> Res {
    if this.is_nullish() {
        return vm.type_err("String.prototype.replace called on null or undefined");
    }
    let (what, with) = (args.get(0), args.get(1));
    if what.is_obj() {
        if all && vm.is_regexp(what)? {
            let f = vm.get(what.as_obj(), a::FLAGS)?;
            if f.is_nullish() || !vm.to_text(f)?.contains('g') {
                return vm.type_err("replaceAll must be called with a global RegExp");
            }
        }
        if let Some(f) = vm.method(what, sym::REPLACE)? {
            return vm.call(f, what, &[this, with]);
        }
    }
    let s = vm.to_str(this)?;
    let w = vm.to_str(what)?;
    let to = if with.is_callable() { None } else { Some(vm.to_str(with)?) };
    let (c, wc) = (s.chars(), w.chars());
    let mut out = Joined::new();
    let mut from = 0;
    let mut at = c.find(wc, 0);
    if at.is_none() {
        return Ok(Value::str(s));
    }
    while let Some(i) = at {
        out.chars(c.slice(from, i));
        match to {
            Some(t) => vm.substitute(&mut out, t.chars(), c, i, wc, &[], UNDEFINED)?,
            None => {
                let r = vm.call(with, UNDEFINED, &[Value::str(w), Value::int(i as i32), Value::str(s)])?;
                out.chars(vm.to_str(r)?.chars());
            }
        }
        from = i + wc.len();
        let next = i + wc.len().max(1);
        at = if all && next <= c.len() { c.find(wc, next) } else { None };
    }
    out.chars(c.slice(from.min(c.len()), c.len()));
    Ok(Value::str(out.text(&mut vm.core)))
}

fn tag(vm: &mut Vm, this: Value, name: &str, tag: &str, attr: Option<(&str, Value)>) -> Res {
    let s = this_text(vm, this, name)?;
    let mut out = format!("<{tag}");
    if let Some((n, v)) = attr {
        let v = vm.to_text(v)?.replace('"', "&quot;");
        out.push_str(&format!(" {n}=\"{v}\""));
    }
    let mut out: Vec<u16> = (out + ">").encode_utf16().collect();
    out.extend(s.chars().iter());
    out.extend(format!("</{tag}>").encode_utf16());
    Ok(vm.ustr(&out))
}

pub fn setup(vm: &mut Vm) {
    let mut r = vm.realm;
    let up = r.proto(P::Object);
    let e = Value::str(vm.empty);
    let mut p = vm.object_of(Class::String, Some(up), Data::Prim(e));
    p.flags |= EXOTIC;
    vm.put(p, a::LENGTH, Value::int(0), 0);
    r.set_proto(P::String, p);
    let c = vm.constructor(P::String, "String", 1, |vm, _, args| {
        let nt = vm.new_target;
        let s = if args.n == 0 {
            vm.empty
        } else if nt.is_undef() && args.get(0).is_sym() {
            let t = vm.core.text_of(args.get(0).as_sym().key);
            vm.str(&t).as_str()
        } else {
            vm.to_str(args.get(0))?
        };
        if nt.is_undef() {
            return Ok(Value::str(s));
        }
        let mut o = vm.object_for(nt, P::String, Class::String, Data::Prim(Value::str(s)))?;
        o.flags |= EXOTIC;
        vm.put(o, a::LENGTH, Value::int(s.len() as i32), 0);
        Ok(Value::obj(o))
    });
    vm.methods_on(
        c,
        &[
            ("fromCharCode", 1, |vm, _, args| {
                if args.n == 1 && args.get(0).is_int() {
                    return Ok(vm.char(args.get(0).as_int() as u16));
                }
                let mut u = Vec::with_capacity(args.n);
                for &v in args.all() {
                    u.push(vm.to_i32(v)? as u16);
                }
                Ok(vm.ustr(&u))
            }),
            ("fromCodePoint", 1, |vm, _, args| {
                let mut u = Vec::new();
                for &v in args.all() {
                    let n = vm.to_num(v)?;
                    if n.trunc() != n || !(0.0..=1114111.0).contains(&n) {
                        let s = number::to_string(n);
                        return vm.range_err(&format!("Invalid code point {s}"));
                    }
                    crate::lexer::push_cp(&mut u, n as u32);
                }
                Ok(vm.ustr(&u))
            }),
            ("raw", 1, |vm, _, args| {
                let o = vm.to_object(args.get(0))?;
                let raw = vm.get(o, a::RAW)?;
                let raw = vm.to_object(raw)?;
                let n = vm.length_of(raw)? as usize;
                let mut out = Vec::new();
                for i in 0..n {
                    let v = vm.get(raw, Key::index(i as u32))?;
                    out.extend(vm.to_str(v)?.chars().iter());
                    if i + 1 < n && i + 1 < args.n {
                        out.extend(vm.to_str(args.get(i + 1))?.chars().iter());
                    }
                }
                Ok(vm.ustr(&out))
            }),
        ],
    );
    fn regex_method(vm: &mut Vm, this: Value, arg: Value, k: Key, name: &str) -> Res {
        if this.is_nullish() {
            return vm.type_err(&format!("String.prototype.{name} called on null or undefined"));
        }
        if arg.is_obj() {
            if k == sym::MATCH_ALL && vm.is_regexp(arg)? {
                let f = vm.get(arg.as_obj(), a::FLAGS)?;
                if f.is_nullish() || !vm.to_text(f)?.contains('g') {
                    return vm.type_err("String.prototype.matchAll called with a non-global RegExp argument");
                }
            }
            if let Some(f) = vm.method(arg, k)? {
                return vm.call(f, arg, &[this]);
            }
        }
        let s = vm.to_str(this)?;
        let pattern = if arg.is_undef() { vm.empty } else { vm.to_str(arg)? };
        let flags = vm.str(if k == sym::MATCH_ALL { "g" } else { "" }).as_str();
        let r = vm.new_regexp(pattern, flags)?;
        vm.invoke_method(r, k, &[Value::str(s)])
    }
    vm.methods_on(
        p,
        &[
            ("at", 1, |vm, this, args| {
                let s = this_text(vm, this, "at")?;
                let i = vm.to_int(args.get(0))?;
                let i = if i < 0.0 { i + s.len() as f64 } else { i };
                if i < 0.0 || i >= s.len() as f64 { Ok(UNDEFINED) } else { Ok(vm.char(s.chars().at(i as usize))) }
            }),
            ("charAt", 1, |vm, this, args| {
                let s = this_text(vm, this, "charAt")?;
                let i = vm.to_int(args.get(0))?;
                if i < 0.0 || i >= s.len() as f64 { Ok(Value::str(vm.empty)) } else { Ok(vm.char(s.chars().at(i as usize))) }
            }),
            ("charCodeAt", 1, |vm, this, args| {
                let s = this_text(vm, this, "charCodeAt")?;
                let i = if args.get(0).is_int() { args.get(0).as_int() as f64 } else { vm.to_int(args.get(0))? };
                if i < 0.0 || i >= s.len() as f64 { Ok(Value::double(f64::NAN)) } else { Ok(Value::int(s.chars().at(i as usize) as i32)) }
            }),
            ("codePointAt", 1, |vm, this, args| {
                let s = this_text(vm, this, "codePointAt")?;
                let i = vm.to_int(args.get(0))?;
                if i < 0.0 || i >= s.len() as f64 {
                    return Ok(UNDEFINED);
                }
                let (c, i) = (s.chars(), i as usize);
                let x = c.at(i) as i32;
                if x & 0xfc00 == 0xd800 && i + 1 < c.len() && c.at(i + 1) & 0xfc00 == 0xdc00 {
                    return Ok(Value::int(0x10000 + ((x - 0xd800) << 10) + (c.at(i + 1) as i32 - 0xdc00)));
                }
                Ok(Value::int(x))
            }),
            ("concat", 1, |vm, this, args| {
                let mut s = this_text(vm, this, "concat")?;
                for &v in args.all() {
                    let t = vm.to_str(v)?;
                    s = vm.concat(s, t)?.as_str();
                }
                Ok(Value::str(s))
            }),
            ("endsWith", 1, |vm, this, args| {
                let s = this_text(vm, this, "endsWith")?;
                let t = plain(vm, args.get(0), "endsWith")?;
                let n = s.len() as f64;
                let end = if args.get(1).is_undef() { n } else { vm.to_int(args.get(1))?.clamp(0.0, n) } as usize;
                Ok(Value::bool(end >= t.len() && s.chars().slice(end - t.len(), end).same(t.chars())))
            }),
            ("includes", 1, |vm, this, args| {
                let s = this_text(vm, this, "includes")?;
                let t = plain(vm, args.get(0), "includes")?;
                let at = vm.to_int(args.get(1))?.clamp(0.0, s.len() as f64) as usize;
                Ok(Value::bool(s.chars().find(t.chars(), at).is_some()))
            }),
            ("indexOf", 1, |vm, this, args| {
                let s = this_text(vm, this, "indexOf")?;
                let t = vm.to_str(args.get(0))?;
                let at = vm.to_int(args.get(1))?.clamp(0.0, s.len() as f64) as usize;
                Ok(Value::int(s.chars().find(t.chars(), at).map_or(-1, |i| i as i32)))
            }),
            ("isWellFormed", 0, |vm, this, _| {
                let s = this_text(vm, this, "isWellFormed")?;
                Ok(Value::bool(char::decode_utf16(s.chars().iter()).all(|c| c.is_ok())))
            }),
            ("lastIndexOf", 1, |vm, this, args| {
                let s = this_text(vm, this, "lastIndexOf")?;
                let t = vm.to_str(args.get(0))?;
                let at = vm.to_num(args.get(1))?;
                let (c, d) = (s.chars(), t.chars());
                if d.len() > c.len() {
                    return Ok(Value::int(-1));
                }
                let top = (c.len() - d.len()) as f64;
                let from = if at.is_nan() { top } else { at.trunc().clamp(0.0, top) } as usize;
                Ok(Value::int((0..=from).rev().find(|&i| c.slice(i, i + d.len()).same(d)).map_or(-1, |i| i as i32)))
            }),
            ("localeCompare", 1, |vm, this, args| {
                let s = this_text(vm, this, "localeCompare")?;
                let t = vm.to_str(args.get(0))?;
                let mut how = Manner { numeric: false, accents: true, case: true };
                if args.get(2).is_obj() {
                    let o = args.get(2).as_obj();
                    let (n, k) = (vm.intern_str("numeric"), vm.intern_str("sensitivity"));
                    let v = vm.get(o, n)?;
                    how.numeric = vm.truthy(v);
                    let v = vm.get(o, k)?;
                    if !v.is_undef() {
                        let k = vm.to_text(v)?;
                        (how.accents, how.case) = (k != "base" && k != "case", k != "base" && k != "accent");
                    }
                }
                Ok(Value::int(compare(s.chars(), t.chars(), how) as i32))
            }),
            ("match", 1, |vm, this, args| regex_method(vm, this, args.get(0), sym::MATCH, "match")),
            ("matchAll", 1, |vm, this, args| regex_method(vm, this, args.get(0), sym::MATCH_ALL, "matchAll")),
            ("normalize", 0, |vm, this, args| {
                let s = this_text(vm, this, "normalize")?;
                let f = if args.get(0).is_undef() { "NFC".into() } else { vm.to_text(args.get(0))? };
                let (compose, compat) = match &f[..] {
                    "NFC" => (true, false),
                    "NFD" => (false, false),
                    "NFKC" => (true, true),
                    "NFKD" => (false, true),
                    _ => return vm.range_err("The normalization form should be one of NFC, NFD, NFKC, NFKD."),
                };
                if s.chars().iter().all(|c| c < 128) {
                    return Ok(Value::str(s));
                }
                Ok(vm.ustr(&crate::normal::normalize(&s.chars().units(), compose, compat)))
            }),
            ("padEnd", 1, |vm, this, args| pad(vm, this, args, false)),
            ("padStart", 1, |vm, this, args| pad(vm, this, args, true)),
            ("repeat", 1, |vm, this, args| {
                let s = this_text(vm, this, "repeat")?;
                let n = vm.to_int(args.get(0))?;
                if n < 0.0 || n.is_infinite() {
                    let t = number::to_string(n);
                    return vm.range_err(&format!("Invalid count value: {t}"));
                }
                if s.is_empty() || n == 0.0 {
                    return Ok(Value::str(vm.empty));
                }
                if n * s.len() as f64 > (1 << 29) as f64 {
                    return vm.range_err("Invalid string length");
                }
                match s.chars() {
                    Chars::One(b) => {
                        let v = b.repeat(n as usize);
                        let len = v.len();
                        Ok(Value::str(vm.core.heap.str(Text::One(v.into()), len)))
                    }
                    Chars::Two(u) => Ok(vm.ustr(&u.repeat(n as usize))),
                }
            }),
            ("replace", 2, |vm, this, args| replace(vm, this, args, false)),
            ("replaceAll", 2, |vm, this, args| replace(vm, this, args, true)),
            ("search", 1, |vm, this, args| regex_method(vm, this, args.get(0), sym::SEARCH, "search")),
            ("slice", 2, |vm, this, args| {
                let s = this_text(vm, this, "slice")?;
                let n = s.len() as f64;
                let a = vm.to_pos(args.get(0), n, 0.0)?;
                let b = vm.to_pos(args.get(1), n, n)?;
                Ok(vm.slice(s, a as usize, b as usize))
            }),
            ("split", 2, |vm, this, args| {
                if this.is_nullish() {
                    return vm.type_err("String.prototype.split called on null or undefined");
                }
                if args.get(0).is_obj() {
                    if let Some(f) = vm.method(args.get(0), sym::SPLIT)? {
                        return vm.call(f, args.get(0), &[this, args.get(1)]);
                    }
                }
                let s = vm.to_str(this)?;
                let limit = if args.get(1).is_undef() { u32::MAX } else { vm.to_i32(args.get(1))? as u32 } as usize;
                let sep = vm.to_str(args.get(0))?;
                if limit == 0 {
                    return Ok(Value::obj(vm.array(Vec::new())));
                }
                if args.get(0).is_undef() {
                    return Ok(Value::obj(vm.array(vec![Value::str(s)])));
                }
                let (c, d) = (s.chars(), sep.chars());
                let mut out = crate::heap::List::new();
                if d.is_empty() {
                    for i in 0..c.len().min(limit) {
                        let v = vm.char(c.at(i));
                        out.push(v);
                    }
                } else {
                    let mut from = 0;
                    while let Some(i) = c.find(d, from) {
                        let v = vm.slice(s, from, i);
                        out.push(v);
                        if out.len() >= limit {
                            break;
                        }
                        from = i + d.len();
                    }
                    if out.len() < limit {
                        let v = vm.slice(s, from, c.len());
                        out.push(v);
                    }
                }
                Ok(Value::obj(vm.array(std::mem::take(&mut *out))))
            }),
            ("startsWith", 1, |vm, this, args| {
                let s = this_text(vm, this, "startsWith")?;
                let t = plain(vm, args.get(0), "startsWith")?;
                let at = vm.to_int(args.get(1))?.clamp(0.0, s.len() as f64) as usize;
                Ok(Value::bool(at + t.len() <= s.len() && s.chars().slice(at, at + t.len()).same(t.chars())))
            }),
            ("substr", 2, |vm, this, args| {
                let s = this_text(vm, this, "substr")?;
                let n = s.len() as f64;
                let a = vm.to_pos(args.get(0), n, 0.0)?;
                let k = if args.get(1).is_undef() { n } else { vm.to_int(args.get(1))? };
                let b = (a + k.max(0.0)).min(n);
                Ok(vm.slice(s, a as usize, b as usize))
            }),
            ("substring", 2, |vm, this, args| {
                let s = this_text(vm, this, "substring")?;
                let n = s.len() as f64;
                let a = vm.to_int(args.get(0))?.clamp(0.0, n);
                let b = if args.get(1).is_undef() { n } else { vm.to_int(args.get(1))?.clamp(0.0, n) };
                Ok(vm.slice(s, a.min(b) as usize, a.max(b) as usize))
            }),
            ("toLocaleLowerCase", 0, |vm, this, _| cased(vm, this, "toLocaleLowerCase", false)),
            ("toLocaleUpperCase", 0, |vm, this, _| cased(vm, this, "toLocaleUpperCase", true)),
            ("toLowerCase", 0, |vm, this, _| cased(vm, this, "toLowerCase", false)),
            ("toString", 0, |vm, this, _| this_string(vm, this)),
            ("toUpperCase", 0, |vm, this, _| cased(vm, this, "toUpperCase", true)),
            ("toWellFormed", 0, |vm, this, _| {
                let s = this_text(vm, this, "toWellFormed")?;
                let t: String = char::decode_utf16(s.chars().iter()).map(|c| c.unwrap_or('\u{fffd}')).collect();
                Ok(vm.str(&t))
            }),
            ("trim", 0, |vm, this, _| {
                let s = this_text(vm, this, "trim")?;
                let (a, b) = number::trimmed(s.chars(), true, true);
                Ok(vm.slice(s, a, b))
            }),
            ("valueOf", 0, |vm, this, _| this_string(vm, this)),
            ("anchor", 1, |vm, this, args| tag(vm, this, "anchor", "a", Some(("name", args.get(0))))),
            ("big", 0, |vm, this, _| tag(vm, this, "big", "big", None)),
            ("blink", 0, |vm, this, _| tag(vm, this, "blink", "blink", None)),
            ("bold", 0, |vm, this, _| tag(vm, this, "bold", "b", None)),
            ("fixed", 0, |vm, this, _| tag(vm, this, "fixed", "tt", None)),
            ("fontcolor", 1, |vm, this, args| tag(vm, this, "fontcolor", "font", Some(("color", args.get(0))))),
            ("fontsize", 1, |vm, this, args| tag(vm, this, "fontsize", "font", Some(("size", args.get(0))))),
            ("italics", 0, |vm, this, _| tag(vm, this, "italics", "i", None)),
            ("link", 1, |vm, this, args| tag(vm, this, "link", "a", Some(("href", args.get(0))))),
            ("small", 0, |vm, this, _| tag(vm, this, "small", "small", None)),
            ("strike", 0, |vm, this, _| tag(vm, this, "strike", "strike", None)),
            ("sub", 0, |vm, this, _| tag(vm, this, "sub", "sub", None)),
            ("sup", 0, |vm, this, _| tag(vm, this, "sup", "sup", None)),
        ],
    );
    fn cased(vm: &mut Vm, this: Value, name: &str, upper: bool) -> Res {
        let s = this_text(vm, this, name)?;
        if let Chars::One(b) = s.chars() {
            if b.is_ascii() {
                if !b.iter().any(|c| if upper { c.is_ascii_lowercase() } else { c.is_ascii_uppercase() }) {
                    return Ok(Value::str(s));
                }
                let v = if upper { b.to_ascii_uppercase() } else { b.to_ascii_lowercase() };
                let n = v.len();
                if n == 1 {
                    return Ok(vm.char(v[0] as u16));
                }
                return Ok(Value::str(vm.core.heap.str(Text::One(v.into()), n)));
            }
        }
        Ok(vm.ustr(&recase(s.chars(), upper)))
    }
    for (n, old, start) in [("trimStart", "trimLeft", true), ("trimEnd", "trimRight", false)] {
        let f: NativeFn = if start {
            |vm, this, _| {
                let s = this_text(vm, this, "trimStart")?;
                let (a, b) = number::trimmed(s.chars(), true, false);
                Ok(vm.slice(s, a, b))
            }
        } else {
            |vm, this, _| {
                let s = this_text(vm, this, "trimEnd")?;
                let (a, b) = number::trimmed(s.chars(), false, true);
                Ok(vm.slice(s, a, b))
            }
        };
        let v = vm.method_on(p, n, 0, f);
        vm.put_name(p, old, v, HIDDEN);
    }
    vm.symbol_method(
        p,
        sym::ITERATOR,
        "[Symbol.iterator]",
        0,
        |vm, this, _| {
            let s = this_text(vm, this, "[Symbol.iterator]")?;
            Ok(vm.iter_object(P::StringIterator, IterData::Str(s, 0)))
        },
        HIDDEN,
    );
}
