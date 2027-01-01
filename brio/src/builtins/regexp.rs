//! RegExp.

use crate::atoms::*;
use crate::builtins::iterator::IterData;
use crate::heap::List;
use crate::realm::P;
use crate::regex::{self, Program};
use crate::value::*;
use crate::vm::Vm;
use std::rc::Rc;

pub struct RegexData {
    pub source: Gc<Str>,
    pub flags: String,
    pub program: Rc<Program>,
}

const NO: u32 = u32::MAX;

impl RegexData {
    fn has(&self, c: char) -> bool {
        self.flags.contains(c)
    }
}

impl Vm {
    fn regex_data(&mut self, pattern: Gc<Str>, flags: Gc<Str>) -> Res<RegexData> {
        let f = flags.to_string();
        let key = (pattern.chars().units(), f);
        let program = match self.regexes.get(&key) {
            Some(p) => p.clone(),
            None => {
                let p = match regex::compile(&key.0, &key.1) {
                    Ok(p) => Rc::new(p),
                    Err(e) => {
                        let s = String::from_utf16_lossy(&key.0);
                        if e.contains("flags") {
                            return self.syntax_err(&format!("Invalid flags supplied to RegExp constructor '{}'", key.1));
                        }
                        return self.syntax_err(&format!("Invalid regular expression: /{s}/{}: {e}", key.1));
                    }
                };
                if self.regexes.len() > 500 {
                    self.regexes.clear();
                }
                self.regexes.insert(key.clone(), p.clone());
                p
            }
        };
        Ok(RegexData { source: pattern, flags: key.1, program })
    }
    /// What a literal gives.
    pub fn new_regexp(&mut self, pattern: Gc<Str>, flags: Gc<Str>) -> Res {
        let d = self.regex_data(pattern, flags)?;
        let shape = self.realm.regexp_shape;
        let mut o = self.core.heap.obj(Class::RegExp, shape, Data::Regex(Box::new(d)));
        o.set_slot(0, Value::int(0));
        Ok(Value::obj(o))
    }

    fn last_index(&mut self, o: Gc<Obj>) -> Res<f64> {
        let v = self.get(o, a::LAST_INDEX)?;
        self.to_length(v)
    }
    /// The groups of a match, with `lastIndex` seen to.
    fn exec_raw(&mut self, o: Gc<Obj>, s: Gc<Str>) -> Res<Option<Vec<u32>>> {
        let d = o.regex().unwrap();
        let at = self.last_index(o)?;
        let (moves, sticky) = (d.has('g') || d.has('y'), d.has('y'));
        let from = if moves { at } else { 0.0 };
        let mut m = None;
        if from <= s.len() as f64 {
            // Not in the middle of a pair.
            let mut i = from as usize;
            let c = s.chars();
            if i > 0 && i < c.len() && (d.has('u') || d.has('v')) && c.at(i) & 0xfc00 == 0xdc00 && c.at(i - 1) & 0xfc00 == 0xd800 {
                i -= 1;
            }
            let p = d.program.clone();
            m = match p.exec(c, i, sticky) {
                Ok(m) => m,
                Err(()) => return self.range_err("Regular expression too complex"),
            };
        }
        match &m {
            None if moves => self.set_or_throw(o, a::LAST_INDEX, Value::int(0))?,
            Some(c) => {
                if moves {
                    self.set_or_throw(o, a::LAST_INDEX, Value::int(c[1] as i32))?;
                }
                self.last_match = (Value::str(s), c.clone());
            }
            _ => {}
        }
        Ok(m)
    }
    fn group_value(&mut self, s: Gc<Str>, c: &[u32], i: usize) -> Value {
        if c[i * 2] == NO || c[i * 2 + 1] == NO { UNDEFINED } else { self.slice(s, c[i * 2] as usize, c[i * 2 + 1] as usize) }
    }
    fn named(&mut self, p: &Program, list: &[Value]) -> Value {
        if p.names.is_empty() {
            return UNDEFINED;
        }
        let g = self.object_of(Class::Object, None, Data::None);
        for (n, at) in &p.names {
            let v = at.iter().map(|&i| list[i as usize]).find(|v| !v.is_undef()).unwrap_or(UNDEFINED);
            let k = self.core.intern(n);
            self.put(g, k, v, ALL);
        }
        Value::obj(g)
    }
    /// What `exec` gives for a match.
    fn match_object(&mut self, o: Gc<Obj>, s: Gc<Str>, c: &[u32]) -> Value {
        let d = o.regex().unwrap();
        let mut l = List::new();
        for i in 0..c.len() / 2 {
            let v = self.group_value(s, c, i);
            l.push(v);
        }
        let groups = self.named(&d.program, &l);
        let mut arr = self.array(std::mem::take(&mut *l));
        // The shape that adding `index`, `input` and `groups` to an array leads to.
        let shape = self.realm.match_shape;
        if shape.count == 3 && arr.shape == self.realm.array_shape {
            arr.shape = shape;
            arr.set_slot(0, Value::int(c[0] as i32));
            arr.set_slot(1, Value::str(s));
            arr.set_slot(2, groups);
        } else {
            self.put(arr, a::INDEX, Value::int(c[0] as i32), ALL);
            self.put(arr, a::INPUT, Value::str(s), ALL);
            self.put(arr, a::GROUPS, groups, ALL);
        }
        if d.has('d') {
            let mut l = List::new();
            for x in c.chunks(2) {
                let v = if x[0] == NO || x[1] == NO { UNDEFINED } else { Value::obj(self.array(vec![Value::int(x[0] as i32), Value::int(x[1] as i32)])) };
                l.push(v);
            }
            let g = self.named(&d.program, &l);
            let ind = self.array(std::mem::take(&mut *l));
            self.put(ind, a::GROUPS, g, ALL);
            self.put(arr, a::INDICES, Value::obj(ind), ALL);
        }
        Value::obj(arr)
    }
    /// Call `exec`, whatever it is.
    fn regexp_exec(&mut self, r: Gc<Obj>, s: Gc<Str>) -> Res<Option<Gc<Obj>>> {
        let f = self.get(r, a::EXEC)?;
        if f == self.realm.regexp_exec && r.class == Class::RegExp {
            let c = self.exec_raw(r, s)?;
            return Ok(c.map(|c| self.match_object(r, s, &c).as_obj()));
        }
        if f.is_callable() {
            let v = self.call(f, Value::obj(r), &[Value::str(s)])?;
            if !v.is_obj() && !v.is_null() {
                return self.type_err("object null or function expected");
            }
            return Ok(v.to_obj());
        }
        if r.class != Class::RegExp {
            return self.incompatible("RegExp.prototype.exec", Value::obj(r));
        }
        let c = self.exec_raw(r, s)?;
        Ok(c.map(|c| self.match_object(r, s, &c).as_obj()))
    }
    /// Is this one of ours that nobody has changed, so that nobody can tell how it is used?
    fn untouched(&mut self, r: Gc<Obj>) -> bool {
        let p = self.realm.proto(P::RegExp);
        r.class == Class::RegExp && r.shape == self.realm.regexp_shape && p.shape == self.realm.regexp_proto_shape && r.slot(0).is_int() && matches!(self.get(r, a::EXEC), Ok(f) if f == self.realm.regexp_exec)
    }
    fn advance(&mut self, r: Gc<Obj>, s: Gc<Str>, unicode: bool) -> Res<()> {
        let i = self.last_index(r)?;
        let n = next_index(s.chars(), i, unicode);
        self.set_or_throw(r, a::LAST_INDEX, Value::num(n))
    }
    fn flags_of(&mut self, r: Gc<Obj>) -> Res<String> {
        let f = self.get(r, a::FLAGS)?;
        self.to_text(f)
    }
}

fn next_index(c: Chars, i: f64, unicode: bool) -> f64 {
    let n = c.len() as f64;
    if unicode && i + 1.0 < n && c.at(i as usize) & 0xfc00 == 0xd800 && c.at(i as usize + 1) & 0xfc00 == 0xdc00 { i + 2.0 } else { i + 1.0 }
}

fn this_obj(vm: &mut Vm, this: Value, name: &str) -> Res<Gc<Obj>> {
    match this.to_obj() {
        Some(o) => Ok(o),
        None => vm.incompatible(&format!("RegExp.prototype.{name}"), this),
    }
}

fn replace(vm: &mut Vm, this: Value, args: Args) -> Res {
    let r = this_obj(vm, this, "[Symbol.replace]")?;
    let s = vm.to_str(args.get(0))?;
    let with = args.get(1);
    let text = if with.is_callable() { None } else { Some(vm.to_str(with)?) };
    if vm.untouched(r) {
        return replace_fast(vm, r, s, with, text);
    }
    let flags = vm.flags_of(r)?;
    let (global, unicode) = (flags.contains('g'), flags.contains(['u', 'v']));
    if global {
        vm.set_or_throw(r, a::LAST_INDEX, Value::int(0))?;
    }
    let mut found = List::new();
    while let Some(m) = vm.regexp_exec(r, s)? {
        found.push(Value::obj(m));
        if !global {
            break;
        }
        let t = vm.get(m, Key::index(0))?;
        if vm.to_str(t)?.is_empty() {
            vm.advance(r, s, unicode)?;
        }
    }
    let c = s.chars();
    let mut out = Joined::new();
    let mut from = 0;
    for i in 0..found.len() {
        let m = found[i].as_obj();
        let n = vm.length_of(m)?.max(1.0) as u32;
        let t = vm.get(m, Key::index(0))?;
        let t = vm.to_str(t)?;
        let at = vm.get(m, a::INDEX)?;
        let at = vm.to_int(at)?.clamp(0.0, c.len() as f64) as usize;
        let mut groups = List::new();
        for k in 1..n {
            let g = vm.get(m, Key::index(k))?;
            groups.push(if g.is_undef() { g } else { Value::str(vm.to_str(g)?) });
        }
        let mut named = vm.get(m, a::GROUPS)?;
        let mut piece = Joined::new();
        match text {
            None => {
                let mut l = List::from(vec![Value::str(t)]);
                l.extend(groups.iter());
                l.extend([Value::int(at as i32), Value::str(s)]);
                if !named.is_undef() {
                    l.push(named);
                }
                let v = vm.call(with, UNDEFINED, &l)?;
                piece.chars(vm.to_str(v)?.chars());
            }
            Some(w) => {
                if !named.is_undef() {
                    named = Value::obj(vm.to_object(named)?);
                }
                vm.substitute(&mut piece, w.chars(), c, at, t.chars(), &groups, named)?;
            }
        }
        if at >= from {
            out.chars(c.slice(from, at));
            out.append(piece);
            from = at + t.len();
        }
    }
    if found.is_empty() {
        return Ok(Value::str(s));
    }
    if from < c.len() {
        out.chars(c.slice(from, c.len()));
    }
    Ok(Value::str(out.text(&mut vm.core)))
}

fn replace_fast(vm: &mut Vm, mut r: Gc<Obj>, s: Gc<Str>, with: Value, text: Option<Gc<Str>>) -> Res {
    let d = r.regex().unwrap();
    let global = d.has('g');
    let unicode = d.has('u') || d.has('v');
    if global {
        r.set_slot(0, Value::int(0));
    }
    let p = d.program.clone();
    let sticky = d.has('y');
    let mut at = if sticky && !global { r.slot(0).as_int().max(0) as usize } else { 0 };
    let c = s.chars();
    let mut out = Joined::new();
    let mut from = 0;
    let mut any = false;
    let simple = text.is_some_and(|t| t.chars().iter().all(|c| c != 36));
    while at <= c.len() {
        let Ok(m) = p.exec(c, at, sticky) else { return vm.range_err("Regular expression too complex") };
        let Some(m) = m else { break };
        any = true;
        let (a, b) = (m[0] as usize, m[1] as usize);
        out.chars(c.slice(from, a));
        match text {
            Some(t) if simple => out.chars(t.chars()),
            _ => {
                let mut l = List::new();
                for i in 0..m.len() / 2 {
                    let v = vm.group_value(s, &m, i);
                    l.push(v);
                }
                let named = vm.named(&p, &l);
                match text {
                    Some(t) => vm.substitute(&mut out, t.chars(), c, a, c.slice(a, b), &l[1..], named)?,
                    None => {
                        vm.last_match = (Value::str(s), m.clone());
                        l.extend([Value::int(a as i32), Value::str(s)]);
                        if !named.is_undef() {
                            l.push(named);
                        }
                        let v = vm.call(with, UNDEFINED, &l)?;
                        out.chars(vm.to_str(v)?.chars());
                    }
                }
            }
        }
        from = b;
        at = if a == b { next_index(c, b as f64, unicode) as usize } else { b };
        vm.last_match = (Value::str(s), m);
        if !global {
            break;
        }
    }
    if sticky && !global {
        r.set_slot(0, Value::int(if any { from as i32 } else { 0 }));
    }
    if !any {
        return Ok(Value::str(s));
    }
    out.chars(c.slice(from.min(c.len()), c.len()));
    Ok(Value::str(out.text(&mut vm.core)))
}

fn split(vm: &mut Vm, this: Value, args: Args) -> Res {
    let r = this_obj(vm, this, "[Symbol.split]")?;
    let s = vm.to_str(args.get(0))?;
    let limit = |vm: &mut Vm| -> Res<usize> { Ok(if args.get(1).is_undef() { u32::MAX } else { vm.to_i32(args.get(1))? as u32 } as usize) };
    let mut out = List::new();
    let c = s.chars();
    if vm.untouched(r) {
        let limit = limit(vm)?;
        let d = r.regex().unwrap();
        let unicode = d.has('u') || d.has('v');
        let p = d.program.clone();
        let (mut from, mut at) = (0, 0);
        if limit == 0 {
            return Ok(Value::obj(vm.array(Vec::new())));
        }
        if c.is_empty() {
            let hit = p.exec(c, 0, true) != Ok(None);
            return Ok(Value::obj(vm.array(if hit { Vec::new() } else { vec![Value::str(s)] })));
        }
        while at < c.len() {
            let Ok(m) = p.exec(c, at, false) else { return vm.range_err("Regular expression too complex") };
            let Some(m) = m else { break };
            let (a, b) = (m[0] as usize, m[1] as usize);
            if a >= c.len() {
                break;
            }
            if b == from || (a == b && a == from) {
                at = next_index(c, a.max(at) as f64, unicode) as usize;
                continue;
            }
            let v = vm.slice(s, from, a);
            out.push(v);
            for i in 1..m.len() / 2 {
                if out.len() >= limit {
                    break;
                }
                let v = vm.group_value(s, &m, i);
                out.push(v);
            }
            if out.len() >= limit {
                return Ok(Value::obj(vm.array(std::mem::take(&mut *out))));
            }
            from = b;
            at = if a == b { next_index(c, b as f64, unicode) as usize } else { b };
        }
        let v = vm.slice(s, from, c.len());
        out.push(v);
        return Ok(Value::obj(vm.array(std::mem::take(&mut *out))));
    }
    let usual = vm.realm.ctor(P::RegExp);
    let ctor = vm.species(r, usual)?;
    let flags = vm.flags_of(r)?;
    let unicode = flags.contains(['u', 'v']);
    let f = if flags.contains('y') { flags } else { flags + "y" };
    let f = vm.str(&f);
    let splitter = vm.make(ctor, &[this, f])?.as_obj();
    let limit = limit(vm)?;
    if limit == 0 {
        return Ok(Value::obj(vm.array(Vec::new())));
    }
    if c.is_empty() {
        let hit = vm.regexp_exec(splitter, s)?.is_some();
        return Ok(Value::obj(vm.array(if hit { Vec::new() } else { vec![Value::str(s)] })));
    }
    let (mut from, mut at) = (0usize, 0f64);
    while at < c.len() as f64 {
        vm.set_or_throw(splitter, a::LAST_INDEX, Value::num(at))?;
        let m = vm.regexp_exec(splitter, s)?;
        let e = vm.last_index(splitter)?.min(c.len() as f64);
        let Some(m) = m.filter(|_| e != from as f64) else {
            at = next_index(c, at, unicode);
            continue;
        };
        let v = vm.slice(s, from, at as usize);
        out.push(v);
        if out.len() >= limit {
            return Ok(Value::obj(vm.array(std::mem::take(&mut *out))));
        }
        from = e as usize;
        let n = vm.length_of(m)?;
        for i in 1..n as u32 {
            let v = vm.get(m, Key::index(i))?;
            out.push(v);
            if out.len() >= limit {
                return Ok(Value::obj(vm.array(std::mem::take(&mut *out))));
            }
        }
        at = e;
    }
    let v = vm.slice(s, from, c.len());
    out.push(v);
    Ok(Value::obj(vm.array(std::mem::take(&mut *out))))
}

/// A pattern as it would be written between slashes.
fn escaped(vm: &mut Vm, s: Gc<Str>) -> Value {
    if s.is_empty() {
        return vm.str("(?:)");
    }
    let mut out = Vec::new();
    let (mut class, mut esc, mut changed) = (false, false, false);
    for c in s.chars().iter() {
        let line = match c {
            10 => "n",
            13 => "r",
            0x2028 => "u2028",
            0x2029 => "u2029",
            _ => "",
        };
        if !line.is_empty() {
            if !esc {
                out.push(92);
            }
            out.extend(line.encode_utf16());
            changed = true;
        } else {
            if c == 47 && !class && !esc {
                out.push(92);
                changed = true;
            }
            out.push(c);
        }
        if esc {
            esc = false;
        } else {
            match c {
                92 => esc = true,
                91 => class = true,
                93 => class = false,
                _ => {}
            }
        }
    }
    if changed { vm.ustr(&out) } else { Value::str(s) }
}

pub fn setup(vm: &mut Vm) {
    let mut r = vm.realm;
    let p = vm.proto_object(P::RegExp, P::Object);
    let root = vm.root_shape(Some(p));
    r.regexp_shape = vm.transition(root, a::LAST_INDEX, WRITABLE);
    let c = vm.constructor(P::RegExp, "RegExp", 2, |vm, _, args| {
        let (mut pat, mut fl) = (args.get(0), args.get(1));
        let is = vm.is_regexp(pat)?;
        let nt = if vm.new_target.is_undef() {
            if is && fl.is_undef() {
                let c = vm.get(pat.as_obj(), a::CONSTRUCTOR)?;
                if c == vm.callee {
                    return Ok(pat);
                }
            }
            vm.callee
        } else {
            vm.new_target
        };
        if let Some(o) = pat.to_obj() {
            if let Some(d) = o.regex() {
                pat = Value::str(d.source);
                if fl.is_undef() {
                    fl = vm.str(&d.flags);
                }
            } else if is {
                pat = vm.get(o, a::SOURCE)?;
                if fl.is_undef() {
                    fl = vm.get(o, a::FLAGS)?;
                }
            }
        }
        let proto = vm.object_for(nt, P::RegExp, Class::Object, Data::None)?.proto();
        let pat = if pat.is_undef() { vm.empty } else { vm.to_str(pat)? };
        let fl = if fl.is_undef() { vm.empty } else { vm.to_str(fl)? };
        let v = vm.new_regexp(pat, fl)?;
        if proto != v.as_obj().proto() {
            vm.set_proto(v.as_obj(), proto)?;
        }
        Ok(v)
    });
    vm.species_on(c);
    vm.method_on(c, "escape", 1, |vm, _, args| {
        if !args.get(0).is_str() {
            return vm.type_err("RegExp.escape requires a string");
        }
        let mut out = String::new();
        let units = args.get(0).as_str().chars().units();
        for (i, c) in char::decode_utf16(units).enumerate() {
            match c {
                Err(e) => out.push_str(&format!("\\u{:04x}", e.unpaired_surrogate())),
                Ok(c) if i == 0 && c.is_ascii_alphanumeric() => out.push_str(&format!("\\x{:02x}", c as u32)),
                Ok(c) if "^$\\.*+?()[]{}|/".contains(c) => out.extend(['\\', c]),
                Ok('\t') => out.push_str("\\t"),
                Ok('\n') => out.push_str("\\n"),
                Ok('\u{b}') => out.push_str("\\v"),
                Ok('\u{c}') => out.push_str("\\f"),
                Ok('\r') => out.push_str("\\r"),
                Ok(c) if ",-=<>#&!%:;@~'`\"".contains(c) || (c.is_whitespace() && (c as u32) < 256) => out.push_str(&format!("\\x{:02x}", c as u32)),
                Ok(c) if c.is_whitespace() || c == '\u{feff}' => out.push_str(&format!("\\u{:04x}", c as u32)),
                Ok(c) => out.push(c),
            }
        }
        Ok(vm.str(&out))
    });
    // What the last match was, for old scripts.
    macro_rules! group {
        ($($i:literal)*) => {$(
            let k = vm.core.intern_str(concat!("$", $i));
            vm.getter_on(c, k, |vm, _, _| {
                let (s, m) = vm.last_match.clone();
                if m.len() <= $i * 2 { return Ok(Value::str(vm.empty)); }
                let v = vm.group_value(s.as_str(), &m, $i);
                Ok(if v.is_undef() { Value::str(vm.empty) } else { v })
            });
        )*};
    }
    group!(1 2 3 4 5 6 7 8 9);
    fn part(vm: &mut Vm, f: fn(usize, usize, usize) -> (usize, usize)) -> Res {
        let (s, m) = vm.last_match.clone();
        if m.is_empty() {
            return Ok(Value::str(vm.empty));
        }
        let (a, b) = f(m[0] as usize, m[1] as usize, s.as_str().len());
        Ok(vm.slice(s.as_str(), a, b))
    }
    for (names, f) in [
        (["lastMatch", "$&"], (|vm, _, _| part(vm, |a, b, _| (a, b))) as NativeFn),
        (["leftContext", "$`"], |vm, _, _| part(vm, |a, _, _| (0, a))),
        (["rightContext", "$'"], |vm, _, _| part(vm, |_, b, n| (b, n))),
        (["input", "$_"], |vm, _, _| part(vm, |_, _, n| (0, n))),
    ] {
        for n in names {
            let k = vm.core.intern_str(n);
            vm.getter_on(c, k, f);
        }
    }
    for n in ["lastParen", "$+"] {
        let k = vm.core.intern_str(n);
        vm.getter_on(c, k, |vm, _, _| {
            let (s, m) = vm.last_match.clone();
            let v = if m.len() > 2 { vm.group_value(s.as_str(), &m, m.len() / 2 - 1) } else { UNDEFINED };
            Ok(if v.is_undef() { Value::str(vm.empty) } else { v })
        });
    }

    r.regexp_exec = vm.method_on(p, "exec", 1, |vm, this, args| {
        let Some(o) = this.to_obj().filter(|o| o.class == Class::RegExp) else { return vm.incompatible("RegExp.prototype.exec", this) };
        let s = vm.to_str(args.get(0))?;
        let c = vm.exec_raw(o, s)?;
        Ok(match c {
            Some(c) => vm.match_object(o, s, &c),
            None => NULL,
        })
    });
    vm.methods_on(
        p,
        &[
            ("test", 1, |vm, this, args| {
                let o = this_obj(vm, this, "test")?;
                let s = vm.to_str(args.get(0))?;
                if o.class == Class::RegExp && vm.get(o, a::EXEC)? == vm.realm.regexp_exec {
                    return Ok(Value::bool(vm.exec_raw(o, s)?.is_some()));
                }
                Ok(Value::bool(vm.regexp_exec(o, s)?.is_some()))
            }),
            ("toString", 0, |vm, this, _| {
                let o = this_obj(vm, this, "toString")?;
                let s = vm.get(o, a::SOURCE)?;
                let s = vm.to_str(s)?;
                let f = vm.get(o, a::FLAGS)?;
                let f = vm.to_str(f)?;
                let u: Vec<u16> = [47].into_iter().chain(s.chars().iter()).chain([47]).chain(f.chars().iter()).collect();
                Ok(vm.ustr(&u))
            }),
            ("compile", 2, |vm, this, args| {
                let Some(o) = this.to_obj().filter(|o| o.class == Class::RegExp) else { return vm.incompatible("RegExp.prototype.compile", this) };
                let (mut pat, mut fl) = (args.get(0), args.get(1));
                if let Some(d) = pat.to_obj().and_then(|o| o.regex()) {
                    if !fl.is_undef() {
                        return vm.type_err("Invalid flags");
                    }
                    pat = Value::str(d.source);
                    fl = vm.str(&d.flags);
                }
                let pat = if pat.is_undef() { vm.empty } else { vm.to_str(pat)? };
                let fl = if fl.is_undef() { vm.empty } else { vm.to_str(fl)? };
                *o.regex().unwrap() = vm.regex_data(pat, fl)?;
                vm.set_or_throw(o, a::LAST_INDEX, Value::int(0))?;
                Ok(this)
            }),
        ],
    );
    vm.getter_on(p, a::FLAGS, |vm, this, _| {
        let o = this_obj(vm, this, "flags")?;
        let mut s = String::new();
        for (k, c) in [(a::HAS_INDICES, 'd'), (a::GLOBAL, 'g'), (a::IGNORE_CASE, 'i'), (a::MULTILINE, 'm'), (a::DOT_ALL, 's'), (a::UNICODE, 'u'), (a::UNICODE_SETS, 'v'), (a::STICKY, 'y')] {
            let v = vm.get(o, k)?;
            if vm.truthy(v) {
                s.push(c);
            }
        }
        Ok(vm.str(&s))
    });
    vm.getter_on(p, a::SOURCE, |vm, this, _| {
        let o = this_obj(vm, this, "source")?;
        match o.regex() {
            Some(d) => Ok(escaped(vm, d.source)),
            None if o == vm.realm.proto(P::RegExp) => Ok(vm.str("(?:)")),
            None => vm.incompatible("RegExp.prototype.source", this),
        }
    });
    macro_rules! flag {
        ($($k:ident $c:literal)*) => {$(
            vm.getter_on(p, a::$k, |vm, this, _| {
                let o = this_obj(vm, this, "flag")?;
                match o.regex() {
                    Some(d) => Ok(Value::bool(d.has($c))),
                    None if o == vm.realm.proto(P::RegExp) => Ok(UNDEFINED),
                    None => vm.incompatible("RegExp.prototype flag getter", this),
                }
            });
        )*};
    }
    flag!(HAS_INDICES 'd' GLOBAL 'g' IGNORE_CASE 'i' MULTILINE 'm' DOT_ALL 's' UNICODE 'u' UNICODE_SETS 'v' STICKY 'y');

    let list: [(Key, &str, u32, NativeFn); 5] = [
        (sym::MATCH, "[Symbol.match]", 1, |vm, this, args| {
            let r = this_obj(vm, this, "[Symbol.match]")?;
            let s = vm.to_str(args.get(0))?;
            let flags = if vm.untouched(r) { r.regex().unwrap().flags.clone() } else { vm.flags_of(r)? };
            if !flags.contains('g') {
                return Ok(vm.regexp_exec(r, s)?.map_or(NULL, Value::obj));
            }
            let unicode = flags.contains(['u', 'v']);
            vm.set_or_throw(r, a::LAST_INDEX, Value::int(0))?;
            let mut out = List::new();
            if vm.untouched(r) {
                while let Some(c) = vm.exec_raw(r, s)? {
                    let v = vm.group_value(s, &c, 0);
                    out.push(v);
                    if c[0] == c[1] {
                        vm.advance(r, s, unicode)?;
                    }
                }
            } else {
                while let Some(m) = vm.regexp_exec(r, s)? {
                    let t = vm.get(m, Key::index(0))?;
                    let t = vm.to_str(t)?;
                    out.push(Value::str(t));
                    if t.is_empty() {
                        vm.advance(r, s, unicode)?;
                    }
                }
            }
            if out.is_empty() {
                return Ok(NULL);
            }
            Ok(Value::obj(vm.array(std::mem::take(&mut *out))))
        }),
        (sym::MATCH_ALL, "[Symbol.matchAll]", 1, |vm, this, args| {
            let r = this_obj(vm, this, "[Symbol.matchAll]")?;
            let s = vm.to_str(args.get(0))?;
            let usual = vm.realm.ctor(P::RegExp);
            let c = vm.species(r, usual)?;
            let f = vm.flags_of(r)?;
            let fv = vm.str(&f);
            let m = vm.make(c, &[this, fv])?;
            let i = vm.last_index(r)?;
            vm.set_or_throw(m.as_obj(), a::LAST_INDEX, Value::num(i))?;
            Ok(vm.iter_object(P::RegExpStringIterator, IterData::Matches(m, Value::str(s), f.contains('g'), f.contains(['u', 'v']))))
        }),
        (sym::REPLACE, "[Symbol.replace]", 2, replace),
        (sym::SEARCH, "[Symbol.search]", 1, |vm, this, args| {
            let r = this_obj(vm, this, "[Symbol.search]")?;
            let s = vm.to_str(args.get(0))?;
            let old = vm.get(r, a::LAST_INDEX)?;
            if !vm.same_value(old, Value::int(0)) {
                vm.set_or_throw(r, a::LAST_INDEX, Value::int(0))?;
            }
            let m = vm.regexp_exec(r, s)?;
            let now = vm.get(r, a::LAST_INDEX)?;
            if !vm.same_value(old, now) {
                vm.set_or_throw(r, a::LAST_INDEX, old)?;
            }
            match m {
                Some(m) => vm.get(m, a::INDEX),
                None => Ok(Value::int(-1)),
            }
        }),
        (sym::SPLIT, "[Symbol.split]", 2, split),
    ];
    for (k, n, len, f) in list {
        vm.symbol_method(p, k, n, len, f, HIDDEN);
    }
    r.regexp_proto_shape = p.shape;

    let i = vm.proto_object(P::RegExpStringIterator, P::Iterator);
    vm.method_on(i, "next", 0, |vm, this, _| {
        let Some(IterData::Matches(r, s, global, unicode)) = this.to_obj().and_then(|o| o.iter()) else { return vm.incompatible("RegExp String Iterator.prototype.next", this) };
        let Some(o) = r.to_obj() else { return Ok(vm.result_object(UNDEFINED, true)) };
        let s = s.as_str();
        let Some(m) = vm.regexp_exec(o, s)? else {
            *r = UNDEFINED;
            return Ok(vm.result_object(UNDEFINED, true));
        };
        if !*global {
            *r = UNDEFINED;
        } else {
            let t = vm.get(m, Key::index(0))?;
            if vm.to_str(t)?.is_empty() {
                vm.advance(o, s, *unicode)?;
            }
        }
        Ok(vm.result_object(Value::obj(m), false))
    });
    vm.tag(i, "RegExp String Iterator");
}
