//! JSON.

use crate::atoms::*;
use crate::heap::List;
use crate::number;
use crate::value::*;
use crate::vm::Vm;

struct Reader<'a> {
    s: Chars<'a>,
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    fn peek(&self) -> u16 {
        if self.at < self.s.len() { self.s.at(self.at) } else { 0xffff }
    }
    fn space(&mut self) {
        while self.at < self.s.len() && matches!(self.s.at(self.at), 9 | 10 | 13 | 32) {
            self.at += 1;
        }
    }
    fn bad<T>(&self, vm: &mut Vm) -> Res<T> {
        if self.at >= self.s.len() {
            return vm.syntax_err("Unexpected end of JSON input");
        }
        let c = String::from_utf16_lossy(&[self.s.at(self.at)]);
        vm.syntax_err(&format!("Unexpected token '{c}' in JSON at position {}", self.at))
    }
    fn string(&mut self, vm: &mut Vm) -> Res<Vec<u16>> {
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let c = self.peek();
            if self.at >= self.s.len() || c < 32 {
                return self.bad(vm);
            }
            self.at += 1;
            match c {
                34 => return Ok(out),
                92 => {
                    let e = self.peek();
                    let x = match e {
                        34 | 47 | 92 => e,
                        98 => 8,
                        102 => 12,
                        110 => 10,
                        114 => 13,
                        116 => 9,
                        117 => {
                            let mut v = 0;
                            for _ in 0..4 {
                                self.at += 1;
                                match char::from_u32(self.peek() as u32).and_then(|c| c.to_digit(16)) {
                                    Some(d) => v = v * 16 + d as u16,
                                    None => return self.bad(vm),
                                }
                            }
                            v
                        }
                        _ => return self.bad(vm),
                    };
                    self.at += 1;
                    out.push(x);
                }
                _ => out.push(c),
            }
        }
    }
    fn value(&mut self, vm: &mut Vm) -> Res {
        self.space();
        match self.peek() {
            34 => {
                // Most strings hold nothing special.
                if let Chars::One(b) = self.s {
                    let from = self.at + 1;
                    let n = b[from..].iter().position(|&c| c == b'"' || c == b'\\' || c < 32);
                    if let Some(n) = n.filter(|&n| b[from + n] == b'"') {
                        self.at = from + n + 1;
                        return Ok(match n {
                            0 => Value::str(vm.empty),
                            1 => vm.char(b[from] as u16),
                            _ => Value::str(vm.core.heap.str(Text::One(b[from..from + n].into()), n)),
                        });
                    }
                }
                let u = self.string(vm)?;
                Ok(vm.ustr(&u))
            }
            91 => {
                self.enter(vm)?;
                let mut l = List::new();
                self.at += 1;
                self.space();
                if self.peek() == 93 {
                    self.at += 1;
                } else {
                    loop {
                        let v = self.value(vm)?;
                        l.push(v);
                        self.space();
                        match self.peek() {
                            44 => self.at += 1,
                            93 => {
                                self.at += 1;
                                break;
                            }
                            _ => return self.bad(vm),
                        }
                    }
                }
                self.depth -= 1;
                Ok(Value::obj(vm.array(std::mem::take(&mut *l))))
            }
            123 => {
                self.enter(vm)?;
                let o = vm.object();
                self.at += 1;
                self.space();
                if self.peek() == 125 {
                    self.at += 1;
                } else {
                    loop {
                        self.space();
                        if self.peek() != 34 {
                            return self.bad(vm);
                        }
                        let k = self.string(vm)?;
                        self.space();
                        if self.peek() != 58 {
                            return self.bad(vm);
                        }
                        self.at += 1;
                        let v = self.value(vm)?;
                        let k = vm.core.intern(&k);
                        vm.create(o, k, v)?;
                        self.space();
                        match self.peek() {
                            44 => self.at += 1,
                            125 => {
                                self.at += 1;
                                break;
                            }
                            _ => return self.bad(vm),
                        }
                    }
                }
                self.depth -= 1;
                Ok(Value::obj(o))
            }
            45 | 48..=57 => self.number(vm),
            c => {
                for (t, v) in [("true", TRUE), ("false", FALSE), ("null", NULL)] {
                    if t.as_bytes()[0] as u16 == c {
                        for b in t.bytes() {
                            if self.peek() != b as u16 {
                                return self.bad(vm);
                            }
                            self.at += 1;
                        }
                        return Ok(v);
                    }
                }
                self.bad(vm)
            }
        }
    }
    fn enter(&mut self, vm: &mut Vm) -> Res<()> {
        self.depth += 1;
        vm.deeper()
    }
    fn number(&mut self, vm: &mut Vm) -> Res {
        let from = self.at;
        let digit = |s: &Self| (48..58).contains(&s.peek());
        if self.peek() == 45 {
            self.at += 1;
        }
        if !digit(self) {
            return self.bad(vm);
        }
        let mut n: i64 = 0;
        if self.peek() == 48 {
            self.at += 1;
        } else {
            while digit(self) {
                n = n.saturating_mul(10).saturating_add(self.peek() as i64 - 48);
                self.at += 1;
            }
        }
        let mut plain = true;
        if self.peek() == 46 {
            plain = false;
            self.at += 1;
            if !digit(self) {
                return self.bad(vm);
            }
            while digit(self) {
                self.at += 1;
            }
        }
        if matches!(self.peek(), 69 | 101) {
            plain = false;
            self.at += 1;
            if matches!(self.peek(), 43 | 45) {
                self.at += 1;
            }
            if !digit(self) {
                return self.bad(vm);
            }
            while digit(self) {
                self.at += 1;
            }
        }
        let neg = self.s.at(from) == 45;
        if plain && n < 1 << 31 && !(neg && n == 0) {
            return Ok(Value::int(if neg { -n } else { n } as i32));
        }
        let t = self.s.slice(from, self.at).to_string();
        Ok(Value::num(t.parse().unwrap_or(f64::NAN)))
    }
}

fn quote(out: &mut Vec<u16>, c: Chars) {
    out.push(34);
    let n = c.len();
    let mut i = 0;
    while i < n {
        let x = c.at(i);
        match x {
            34 | 92 => out.extend([92, x]),
            8 => out.extend([92, 98]),
            9 => out.extend([92, 116]),
            10 => out.extend([92, 110]),
            12 => out.extend([92, 102]),
            13 => out.extend([92, 114]),
            0..=31 => out.extend(format!("\\u{x:04x}").encode_utf16()),
            0xd800..=0xdfff => {
                if x < 0xdc00 && i + 1 < n && c.at(i + 1) & 0xfc00 == 0xdc00 {
                    out.extend([x, c.at(i + 1)]);
                    i += 1;
                } else {
                    out.extend(format!("\\u{x:04x}").encode_utf16());
                }
            }
            _ => out.push(x),
        }
        i += 1;
    }
    out.push(34);
}

struct Writer {
    out: Vec<u16>,
    with: Value,
    only: Option<Vec<Key>>,
    gap: Vec<u16>,
    indent: Vec<u16>,
    path: Vec<Gc<Obj>>,
}

impl Writer {
    /// False: nothing to write for this.
    fn value(&mut self, vm: &mut Vm, holder: Option<Gc<Obj>>, k: Key, mut v: Value) -> Res<bool> {
        if v.is_obj() || v.is_big() {
            let f = vm.get_v(v, a::TO_JSON)?;
            if f.is_callable() {
                let key = vm.key_value(k);
                v = vm.call(f, v, &[key])?;
            }
        }
        if !self.with.is_undef() {
            let h = match holder {
                Some(h) => h,
                None => {
                    let h = vm.object();
                    vm.create(h, k, v)?;
                    h
                }
            };
            let key = vm.key_value(k);
            v = vm.call(self.with, Value::obj(h), &[key, v])?;
        }
        if let Some(o) = v.to_obj() {
            match o.class {
                Class::Number => v = Value::num(vm.to_num(v)?),
                Class::String => v = Value::str(vm.to_str(v)?),
                Class::Boolean | Class::BigInt => v = o.prim().unwrap_or(v),
                _ => {}
            }
        }
        if v.is_str() {
            quote(&mut self.out, v.as_str().chars());
        } else if v.is_num() {
            let x = v.as_num();
            let s = if x.is_finite() { number::to_string(x) } else { "null".into() };
            self.out.extend(s.encode_utf16());
        } else if v.is_null() || v.is_bool() {
            self.out.extend(if v.is_null() { "null" } else if v == TRUE { "true" } else { "false" }.encode_utf16());
        } else if v.is_big() {
            return vm.type_err("Do not know how to serialize a BigInt");
        } else if v.is_obj() && !v.is_callable() {
            self.object(vm, v.as_obj())?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }
    fn line(&mut self) {
        if !self.gap.is_empty() {
            self.out.push(10);
            self.out.extend(&self.indent);
        }
    }
    fn object(&mut self, vm: &mut Vm, o: Gc<Obj>) -> Res<()> {
        vm.deeper()?;
        if self.path.contains(&o) {
            return vm.type_err("Converting circular structure to JSON");
        }
        self.path.push(o);
        let old = self.indent.len();
        let gap = self.gap.clone();
        self.indent.extend(gap);
        let array = vm.is_array(Value::obj(o))?;
        self.out.push(if array { 91 } else { 123 });
        let mut first = true;
        if array {
            let n = vm.length_of(o)?;
            let mut i = 0.0;
            while i < n {
                if !first {
                    self.out.push(44);
                }
                first = false;
                self.line();
                let k = vm.key_num(i);
                let v = vm.get(o, k)?;
                if !self.value(vm, Some(o), k, v)? {
                    self.out.extend("null".encode_utf16());
                }
                i += 1.0;
            }
        } else {
            let keys = match &self.only {
                Some(l) => l.clone(),
                None => {
                    let mut l = Vec::new();
                    for k in vm.own_keys(o)? {
                        if !vm.core.is_symbol(k) && vm.get_own(o, k)?.is_some_and(|d| d.flags & ENUMERABLE != 0) {
                            l.push(k);
                        }
                    }
                    l
                }
            };
            for k in keys {
                let v = vm.get(o, k)?;
                let back = self.out.len();
                if !first {
                    self.out.push(44);
                }
                self.line();
                let name = vm.key_value(k);
                quote(&mut self.out, name.as_str().chars());
                self.out.push(58);
                if !self.gap.is_empty() {
                    self.out.push(32);
                }
                if self.value(vm, Some(o), k, v)? {
                    first = false;
                } else {
                    self.out.truncate(back);
                }
            }
        }
        self.indent.truncate(old);
        if !first {
            self.line();
        }
        self.out.push(if array { 93 } else { 125 });
        self.path.pop();
        Ok(())
    }
}

impl Vm {
    pub fn json_parse(&mut self, s: Gc<Str>) -> Res {
        let mut r = Reader { s: s.chars(), at: 0, depth: 0 };
        let v = r.value(self)?;
        r.space();
        if r.at < r.s.len() { r.bad(self) } else { Ok(v) }
    }
    pub fn json_text(&mut self, v: Value, with: Value, space: Value) -> Res {
        let mut w = Writer { out: Vec::new(), with: UNDEFINED, only: None, gap: Vec::new(), indent: Vec::new(), path: Vec::new() };
        if with.is_callable() {
            w.with = with;
        } else if self.is_array(with)? {
            let o = with.as_obj();
            let n = self.length_of(o)?;
            let mut l = Vec::new();
            for i in 0..n as u32 {
                let x = self.get(o, Key::index(i))?;
                if x.is_str() || x.is_num() || x.to_obj().is_some_and(|o| matches!(o.class, Class::String | Class::Number)) {
                    let s = self.to_str(x)?;
                    let k = self.core.key_of(s);
                    if !l.contains(&k) {
                        l.push(k);
                    }
                }
            }
            w.only = Some(l);
        }
        let mut space = space;
        if let Some(o) = space.to_obj() {
            match o.class {
                Class::Number => space = Value::num(self.to_num(space)?),
                Class::String => space = Value::str(self.to_str(space)?),
                _ => {}
            }
        }
        if space.is_num() {
            w.gap = vec![32; space.as_num().clamp(0.0, 10.0) as usize];
        } else if space.is_str() {
            w.gap = space.as_str().chars().iter().take(10).collect();
        }
        if !w.value(self, None, a::EMPTY, v)? {
            return Ok(UNDEFINED);
        }
        Ok(self.ustr(&w.out))
    }
    fn revive(&mut self, o: Gc<Obj>, k: Key, f: Value) -> Res {
        self.deeper()?;
        let v = self.get(o, k)?;
        if let Some(x) = v.to_obj() {
            let keys = if self.is_array(v)? {
                let n = self.length_of(x)?;
                (0..n as u32).map(Key::index).collect()
            } else {
                let mut l = self.own_keys(x)?;
                l.retain(|&k| !self.core.is_symbol(k));
                l
            };
            for k in keys {
                if !k.is_index() && self.get_own(x, k)?.is_none_or(|d| d.flags & ENUMERABLE == 0) {
                    continue;
                }
                let n = self.revive(x, k, f)?;
                if n.is_undef() {
                    self.delete(x, k)?;
                } else {
                    self.create(x, k, n)?;
                }
            }
        }
        let key = self.key_value(k);
        self.call(f, Value::obj(o), &[key, v])
    }
}

pub fn setup(vm: &mut Vm) {
    let j = vm.object();
    vm.tag(j, "JSON");
    vm.methods_on(
        j,
        &[
            ("parse", 2, |vm, _, args| {
                let s = vm.to_str(args.get(0))?;
                let v = vm.json_parse(s)?;
                if !args.get(1).is_callable() {
                    return Ok(v);
                }
                let h = vm.object();
                vm.create(h, a::EMPTY, v)?;
                vm.revive(h, a::EMPTY, args.get(1))
            }),
            ("stringify", 3, |vm, _, args| vm.json_text(args.get(0), args.get(1), args.get(2))),
        ],
    );
    let g = vm.realm.global;
    vm.put_name(g, "JSON", Value::obj(j), HIDDEN);
}
