//! Objects: finding, setting, defining and deleting properties, and what makes some kinds of
//! objects differ from the ordinary.

use crate::atoms::*;
use crate::heap::LIVE;
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;

/// A property, or part of one as given to `defineProperty`.
#[derive(Clone, Copy)]
pub struct Desc {
    pub value: Value,
    pub get: Value,
    pub set: Value,
    pub flags: u8,
    pub has: u8,
}

pub const HAS_VALUE: u8 = 1;
pub const HAS_WRITABLE: u8 = 2;
pub const HAS_ENUMERABLE: u8 = 4;
pub const HAS_CONFIGURABLE: u8 = 8;
pub const HAS_GET: u8 = 16;
pub const HAS_SET: u8 = 32;
const HAS_DATA: u8 = HAS_VALUE | HAS_WRITABLE | HAS_ENUMERABLE | HAS_CONFIGURABLE;

impl Desc {
    pub fn data(value: Value, flags: u8) -> Desc {
        Desc { value, get: UNDEFINED, set: UNDEFINED, flags, has: HAS_DATA }
    }
    pub fn accessor(get: Value, set: Value, flags: u8) -> Desc {
        Desc { value: UNDEFINED, get, set, flags: flags | ACCESSOR, has: HAS_GET | HAS_SET | HAS_ENUMERABLE | HAS_CONFIGURABLE }
    }
    pub fn is_accessor(&self) -> bool {
        self.has & (HAS_GET | HAS_SET) != 0
    }
    pub fn is_data(&self) -> bool {
        self.has & (HAS_VALUE | HAS_WRITABLE) != 0
    }
}

/// How many properties objects with a shared shape may have.
const SHARED: u32 = 64;

/// A number in its usual form, which typed arrays take for an index even when it is none.
fn numeric(c: Chars) -> bool {
    if c.is_empty() || !matches!(c.at(0), 45 | 48..=57 | 73 | 78) {
        return false;
    }
    let s = c.to_string();
    s == "-0" || crate::number::to_string(crate::number::from_text(c)) == s
}

impl Vm {
    // Shapes.

    /// The shape of an object with this prototype and no properties.
    pub fn root_shape(&mut self, proto: Option<Gc<Obj>>) -> Gc<Shape> {
        let k = proto.map_or(0, |p| p.0 as usize);
        if let Some(&s) = self.roots.get(&k) {
            return s;
        }
        if let Some(mut p) = proto {
            p.flags |= IS_PROTO;
        }
        let s = self.new_shape(Shape { mark: LIVE, own: false, count: 0, proto, key: Key::NONE, flags: 0, parent: None, next: Vec::new(), table: None });
        self.roots.insert(k, s);
        s
    }
    fn new_shape(&mut self, s: Shape) -> Gc<Shape> {
        self.core.heap.since += 128;
        self.core.heap.shapes.alloc(s)
    }

    /// The shape after adding a property.
    pub fn transition(&mut self, mut s: Gc<Shape>, k: Key, flags: u8) -> Gc<Shape> {
        if let Some(n) = s.next.iter().find(|n| n.0 == k && n.1 == flags) {
            return n.2;
        }
        // The table goes along: the old shape can make a new one if it is asked again.
        let table = s.table.take().map(|mut t| {
            t.add(k, flags);
            t
        });
        let n = self.new_shape(Shape { mark: LIVE, own: false, count: s.count + 1, proto: s.proto, key: k, flags, parent: Some(s), next: Vec::new(), table });
        s.next.push((k, flags, n));
        n
    }

    /// Give an object a shape of its own, or a new one: what was remembered about the old is void.
    fn own_shape(&mut self, mut o: Gc<Obj>) -> Gc<Shape> {
        let mut old = o.shape;
        let table = match old.table.take() {
            Some(t) if old.own => t,
            t => {
                let list = match &t {
                    Some(t) => t.entries.clone(),
                    None => old.list(),
                };
                old.table = t;
                Box::new(Table::of(list))
            }
        };
        let s = self.new_shape(Shape { mark: LIVE, own: true, count: table.entries.len() as u32, proto: old.proto, key: Key::NONE, flags: 0, parent: None, next: Vec::new(), table: Some(table) });
        o.shape = s;
        if o.has(IS_PROTO) {
            self.epoch += 1;
        }
        s
    }

    fn in_chain(&self, mut o: Option<Gc<Obj>>, k: Key) -> bool {
        while let Some(p) = o {
            if p.shape.find(k).is_some() {
                return true;
            }
            o = p.proto();
        }
        false
    }

    /// Add a property that is known not to be there.
    pub fn add_slot(&mut self, mut o: Gc<Obj>, k: Key, flags: u8, v: Value) {
        if o.has(IS_PROTO) {
            self.epoch += 1;
        }
        if !o.shape.own && o.shape.count >= SHARED {
            self.own_shape(o);
        }
        let i = if o.shape.own {
            if self.in_chain(o.proto(), k) {
                self.epoch += 1;
            }
            let mut s = o.shape;
            let i = s.table.as_mut().unwrap().add(k, flags);
            s.count = i as u32 + 1;
            i
        } else {
            let n = self.transition(o.shape, k, flags);
            o.shape = n;
            n.count as usize - 1
        };
        if i >= o.cap as usize {
            self.core.heap.since += o.cap as usize * 16;
            o.reserve(i);
        }
        o.set_slot(i, v);
    }

    fn set_flags(&mut self, o: Gc<Obj>, i: usize, flags: u8) {
        let mut s = self.own_shape(o);
        s.table.as_mut().unwrap().entries[i].1 = flags;
    }

    fn remove_slot(&mut self, mut o: Gc<Obj>, i: usize) {
        let mut s = self.own_shape(o);
        let t = s.table.as_mut().unwrap();
        t.remove(i);
        o.set_slot(i, UNDEFINED);
        if t.gone > 16 && t.gone as usize * 2 > t.entries.len() {
            let mut to = 0;
            for from in 0..t.entries.len() {
                if t.entries[from].0 != Key::NONE {
                    let v = o.slot(from);
                    o.set_slot(to, v);
                    to += 1;
                }
            }
            t.compact();
            s.count = to as u32;
        }
    }

    // Making objects.

    pub fn object_of(&mut self, class: Class, proto: Option<Gc<Obj>>, data: Data) -> Gc<Obj> {
        let s = self.root_shape(proto);
        self.core.heap.obj(class, s, data)
    }
    /// `{}`
    #[inline]
    pub fn object(&mut self) -> Gc<Obj> {
        let s = self.realm.object_shape;
        self.core.heap.obj(Class::Object, s, Data::None)
    }
    /// An object with the prototype that a constructor asks for.
    pub fn object_for(&mut self, new_target: Value, usual: P, class: Class, data: Data) -> Res<Gc<Obj>> {
        let Some(nt) = new_target.to_obj() else {
            let p = self.realm.proto(usual);
            return Ok(self.object_of(class, Some(p), data));
        };
        if let Some(c) = nt.closure() {
            // The usual case: the same function makes object after object.
            {
                let p = self.get(nt, a::PROTOTYPE)?;
                if p.is_obj() {
                    let s = match c.made {
                        Some(s) if s.proto == Some(p.as_obj()) => s,
                        _ => {
                            let s = self.root_shape(Some(p.as_obj()));
                            c.made = Some(s);
                            s
                        }
                    };
                    return Ok(self.core.heap.obj(class, s, data));
                }
            }
        }
        let p = self.get(nt, a::PROTOTYPE)?;
        let p = match p.to_obj() {
            Some(p) => p,
            None => self.realm_of(nt)?.proto(usual),
        };
        Ok(self.object_of(class, Some(p), data))
    }
    pub fn realm_of(&mut self, f: Gc<Obj>) -> Res<Gc<crate::realm::Realm>> {
        match &f.data {
            Data::Func(c) => Ok(c.realm),
            Data::Native(n) => Ok(n.realm),
            Data::Bound(b) => self.realm_of(b.target),
            Data::Proxy(p) => match p.0.to_obj() {
                Some(t) => self.realm_of(t),
                None => self.type_err("Cannot perform 'get' on a proxy that has been revoked"),
            },
            _ => Ok(self.realm),
        }
    }
    pub fn array(&mut self, elems: Vec<Value>) -> Gc<Obj> {
        let s = self.realm.array_shape;
        self.core.heap.since += elems.len() * 8;
        let mut o = self.core.heap.obj(Class::Array, s, Data::None);
        o.len = elems.len() as u32;
        o.elems = elems;
        o
    }

    /// The `prototype` of a function, made when first asked for, or the `Temporal` of a global object.
    #[cold]
    pub fn lazy_proto(&mut self, mut f: Gc<Obj>) -> Value {
        if f.class != Class::Function {
            return crate::builtins::temporal::for_global(self, f);
        }
        f.flags &= !LAZY_PROTO;
        let i = f.shape.find(a::PROTOTYPE).map_or(0, |x| x.0);
        let kind = f.closure().map(|c| (c.code.is_gen, c.code.is_async, c.realm));
        let o = match kind {
            Some((true, is_async, r)) => {
                let p = r.proto(if is_async { P::AsyncGenerator } else { P::Generator });
                self.object_of(Class::Object, Some(p), Data::None)
            }
            _ => {
                let r = kind.map_or(self.realm, |k| k.2);
                let o = self.object_of(Class::Object, Some(r.proto(P::Object)), Data::None);
                self.add_slot(o, a::CONSTRUCTOR, HIDDEN, Value::obj(f));
                o
            }
        };
        f.set_slot(i, Value::obj(o));
        Value::obj(o)
    }

    // Finding.

    pub fn get(&mut self, o: Gc<Obj>, k: Key) -> Res {
        self.get_from(o, k, Value::obj(o))
    }
    pub fn get_name(&mut self, o: Gc<Obj>, name: &str) -> Res {
        let k = self.core.intern_str(name);
        self.get(o, k)
    }
    /// A property of an object, with `this` for getters.
    #[inline]
    pub fn get_from(&mut self, o: Gc<Obj>, k: Key, this: Value) -> Res {
        let f = &self.found[(o.shape.0 as usize >> 4 ^ k.0 as usize) % crate::vm::FOUND];
        if f.shape == o.shape.0 && f.key == k && f.epoch == self.epoch {
            let v = if f.holder.is_null() { o.slot(f.slot as usize) } else { Gc(f.holder).slot(f.slot as usize) };
            if !v.is_empty() {
                return Ok(v);
            }
        }
        self.get_far(o, k, this)
    }
    #[inline(never)]
    fn get_far(&mut self, start: Gc<Obj>, k: Key, this: Value) -> Res {
        let mut o = start;
        // Can the outcome be remembered by shape?
        let mut plain = !k.is_index() && k != a::LENGTH;
        loop {
            plain &= !o.has(EXOTIC);
            if o.has(EXOTIC) {
                if let Some(v) = self.exotic_get(o, k, this)? {
                    return Ok(v);
                }
            }
            if k.is_index() && !o.has(SPARSE) {
                if let Some(&v) = o.elems.get(k.as_index() as usize) {
                    if !v.is_empty() {
                        return Ok(v);
                    }
                }
            } else if k == a::LENGTH && o.class == Class::Array {
                return Ok(Value::num(o.len as f64));
            } else if let Some((i, f)) = o.shape.find(k) {
                let v = o.slot(i);
                if f & ACCESSOR != 0 {
                    let g = v.as_env().get(0);
                    return if g.is_undef() { Ok(UNDEFINED) } else { self.call(g, this, &[]) };
                }
                if v.is_empty() {
                    return Ok(self.lazy_proto(o));
                }
                if plain {
                    let at = (start.shape.0 as usize >> 4 ^ k.0 as usize) % crate::vm::FOUND;
                    let holder = if o == start { std::ptr::null_mut() } else { o.0 };
                    self.found[at] = crate::vm::Found { shape: start.shape.0, holder, key: k, epoch: self.epoch, slot: i as u32 };
                }
                return Ok(v);
            }
            match o.proto() {
                Some(p) => o = p,
                None => return Ok(UNDEFINED),
            }
        }
    }
    fn exotic_get(&mut self, o: Gc<Obj>, k: Key, this: Value) -> Res<Option<Value>> {
        match o.class {
            Class::Proxy => self.proxy_get(o, k, this).map(Some),
            Class::Typed => {
                if k.is_index() {
                    return Ok(Some(self.typed_get(o, k.as_index() as usize).unwrap_or(UNDEFINED)));
                }
                Ok(if self.is_numeric(k) { Some(UNDEFINED) } else { None })
            }
            Class::String | Class::Arguments => Ok(self.exotic_own(o, k)?.map(|d| d.value)),
            Class::Namespace => self.namespace_get(o, k).map(Some),
            _ => Ok(None),
        }
    }
    pub fn is_numeric(&self, k: Key) -> bool {
        let v = self.core.atoms.list[k.0 as usize];
        v.is_str() && numeric(v.as_str().chars())
    }

    /// The object that has the properties of a primitive value.
    pub fn proto_of_prim(&mut self, v: Value) -> Option<Gc<Obj>> {
        let p = if v.is_str() {
            P::String
        } else if v.is_num() {
            P::Number
        } else if v.is_bool() {
            P::Boolean
        } else if v.is_sym() {
            P::Symbol
        } else if v.is_big() {
            P::BigInt
        } else {
            return None;
        };
        Some(self.realm.proto(p))
    }
    /// A property of any value.
    pub fn get_v(&mut self, v: Value, k: Key) -> Res {
        if v.is_obj() {
            return self.get_from(v.as_obj(), k, v);
        }
        if v.is_str() {
            let s = v.as_str();
            if k == a::LENGTH {
                return Ok(Value::int(s.len as i32));
            }
            if k.is_index() && k.as_index() < s.len {
                return Ok(self.char(s.chars().at(k.as_index() as usize)));
            }
        }
        match self.proto_of_prim(v) {
            Some(p) => self.get_from(p, k, v),
            None => {
                debug_assert!(!v.is_empty(), "a value that is missing");
                let (n, w) = (self.core.text_of(k), self.describe(v));
                self.type_err(&format!("Cannot read properties of {w} (reading '{n}')"))
            }
        }
    }
    /// A method; nothing if it is undefined or null.
    pub fn method(&mut self, v: Value, k: Key) -> Res<Option<Value>> {
        let f = self.get_v(v, k)?;
        if f.is_nullish() {
            return Ok(None);
        }
        if !f.is_callable() {
            return self.not_callable(f).map(Some);
        }
        Ok(Some(f))
    }
    pub fn invoke_method(&mut self, v: Value, k: Key, args: &[Value]) -> Res {
        let f = self.get_v(v, k)?;
        if !f.is_callable() {
            let n = self.core.text_of(k);
            return self.type_err(&format!("{n} is not a function"));
        }
        self.call(f, v, args)
    }

    fn pair(v: Value, flags: u8) -> Desc {
        Desc::accessor(v.as_env().get(0), v.as_env().get(1), flags)
    }
    /// The object's own property.
    pub fn get_own(&mut self, o: Gc<Obj>, k: Key) -> Res<Option<Desc>> {
        if o.has(EXOTIC) {
            match o.class {
                Class::Proxy => return self.proxy_get_own(o, k),
                Class::Typed if k.is_index() => return Ok(self.typed_get(o, k.as_index() as usize).map(|v| Desc::data(v, ALL))),
                Class::Typed if self.is_numeric(k) => return Ok(None),
                Class::Namespace => return self.namespace_own(o, k),
                _ => {}
            }
            if let Some(d) = self.exotic_own(o, k)? {
                return Ok(Some(d));
            }
        }
        Ok(self.plain_own(o, k))
    }
    fn exotic_own(&mut self, o: Gc<Obj>, k: Key) -> Res<Option<Desc>> {
        match o.class {
            Class::String => {
                let s = o.prim().unwrap_or(UNDEFINED).as_str();
                if k == a::LENGTH {
                    return Ok(Some(Desc::data(Value::int(s.len as i32), 0)));
                }
                if k.is_index() && k.as_index() < s.len {
                    return Ok(Some(Desc::data(self.char(s.chars().at(k.as_index() as usize)), ENUMERABLE)));
                }
            }
            Class::Arguments if k.is_index() => {
                if let (Some(v), Some(mut d)) = (self.mapped(o, k), self.plain_own(o, k)) {
                    d.value = v;
                    return Ok(Some(d));
                }
            }
            _ => {}
        }
        Ok(None)
    }
    /// The value of the parameter that an element of `arguments` is.
    fn mapped(&self, o: Gc<Obj>, k: Key) -> Option<Value> {
        let m = o.args()?;
        let s = *m.1.get(k.as_index() as usize)?;
        (s != u32::MAX).then(|| m.0.get(s as usize))
    }
    pub fn plain_own(&mut self, o: Gc<Obj>, k: Key) -> Option<Desc> {
        if k.is_index() && !o.has(SPARSE) {
            let v = *o.elems.get(k.as_index() as usize)?;
            if v.is_empty() {
                return None;
            }
            let f = if o.has(FROZEN) { ENUMERABLE } else if o.has(SEALED) { WRITABLE | ENUMERABLE } else { ALL };
            return Some(Desc::data(v, f));
        }
        if k == a::LENGTH && o.class == Class::Array {
            return Some(Desc::data(Value::num(o.len as f64), if o.has(FIXED) { 0 } else { WRITABLE }));
        }
        let (i, f) = o.shape.find(k)?;
        let v = o.slot(i);
        if f & ACCESSOR != 0 {
            return Some(Self::pair(v, f));
        }
        Some(Desc::data(if v.is_empty() { self.lazy_proto(o) } else { v }, f))
    }
    pub fn has_own(&mut self, o: Gc<Obj>, k: Key) -> Res<bool> {
        Ok(self.get_own(o, k)?.is_some())
    }
    pub fn has(&mut self, o: Gc<Obj>, k: Key) -> Res<bool> {
        let mut o = o;
        loop {
            if o.class == Class::Proxy {
                return self.proxy_has(o, k);
            }
            // A module has what it exports, whether or not that has a value yet.
            if o.class == Class::Namespace && self.namespace_find(o, k).is_some() {
                return Ok(true);
            }
            if self.get_own(o, k)?.is_some() {
                return Ok(true);
            }
            if o.class == Class::Typed && (k.is_index() || self.is_numeric(k)) {
                return Ok(false);
            }
            match o.proto() {
                Some(p) => o = p,
                None => return Ok(false),
            }
        }
    }

    // Setting.

    pub fn set(&mut self, o: Gc<Obj>, k: Key, v: Value) -> Res<bool> {
        self.set_from(o, k, v, Value::obj(o))
    }
    /// Set, and throw if that does not work.
    pub fn set_or_throw(&mut self, o: Gc<Obj>, k: Key, v: Value) -> Res<()> {
        if !self.set(o, k, v)? { self.cannot_set(Value::obj(o), k) } else { Ok(()) }
    }
    #[cold]
    pub fn cannot_set(&mut self, _: Value, k: Key) -> Res<()> {
        let n = self.core.text_of(k);
        self.type_err(&format!("Cannot assign to read only property '{n}' of object"))
    }
    pub fn set_name(&mut self, o: Gc<Obj>, name: &str, v: Value) -> Res<bool> {
        let k = self.core.intern_str(name);
        self.set(o, k, v)
    }

    pub fn set_from(&mut self, o: Gc<Obj>, k: Key, v: Value, this: Value) -> Res<bool> {
        let mut p = o;
        loop {
            let mine = this.is_obj() && this.as_obj() == p;
            if p.has(EXOTIC) {
                match p.class {
                    Class::Proxy => return self.proxy_set(p, k, v, this),
                    Class::Typed if k.is_index() || self.is_numeric(k) => {
                        if mine {
                            self.typed_set(p, if k.is_index() { k.as_index() as usize } else { usize::MAX }, v)?;
                            return Ok(true);
                        }
                        if !k.is_index() || self.typed_get(p, k.as_index() as usize).is_none() {
                            return Ok(true);
                        }
                        break;
                    }
                    Class::Namespace => return Ok(false),
                    Class::String if self.exotic_own(p, k)?.is_some() => return Ok(false),
                    Class::Arguments if mine && k.is_index() && self.mapped(p, k).is_some() => {
                        let m = p.args().unwrap();
                        let mut e = m.0;
                        e.set(m.1[k.as_index() as usize] as usize, v);
                    }
                    _ => {}
                }
            }
            if k.is_index() && !p.has(SPARSE) {
                let i = k.as_index() as usize;
                if p.elems.get(i).is_some_and(|x| !x.is_empty()) {
                    if p.has(FROZEN) {
                        return Ok(false);
                    }
                    if !mine {
                        break;
                    }
                    p.elems[i] = v;
                    return Ok(true);
                }
            } else if k == a::LENGTH && p.class == Class::Array {
                if p.has(FIXED) {
                    return Ok(false);
                }
                if !mine {
                    break;
                }
                return self.set_length(p, v);
            } else if let Some((i, f)) = p.shape.find(k) {
                if f & ACCESSOR != 0 {
                    let s = p.slot(i).as_env().get(1);
                    if s.is_undef() {
                        return Ok(false);
                    }
                    self.call(s, this, &[v])?;
                    return Ok(true);
                }
                if f & WRITABLE == 0 {
                    return Ok(false);
                }
                if !mine {
                    break;
                }
                p.set_slot(i, v);
                p.flags &= !LAZY_PROTO;
                return Ok(true);
            }
            match p.proto() {
                Some(q) => p = q,
                None => break,
            }
        }
        let Some(r) = this.to_obj() else { return Ok(false) };
        if r != o || r.has(EXOTIC) {
            return match self.get_own(r, k)? {
                Some(d) if d.is_accessor() || d.flags & WRITABLE == 0 => Ok(false),
                Some(_) => self.define(r, k, Desc { has: HAS_VALUE, ..Desc::data(v, 0) }),
                None => self.define(r, k, Desc::data(v, ALL)),
            };
        }
        if !r.has(EXTENSIBLE) {
            return Ok(false);
        }
        self.add(r, k, ALL, v)
    }
    /// Set a property of any value, as `value.key = v` does.
    pub fn set_v(&mut self, t: Value, k: Key, v: Value) -> Res<bool> {
        if let Some(o) = t.to_obj() {
            return self.set_from(o, k, v, t);
        }
        match self.proto_of_prim(t) {
            Some(p) => {
                if t.is_str() && (k == a::LENGTH || (k.is_index() && k.as_index() < t.as_str().len)) {
                    return Ok(false);
                }
                self.set_from(p, k, v, t)
            }
            None => {
                let (n, w) = (self.core.text_of(k), self.describe(t));
                self.type_err(&format!("Cannot set properties of {w} (setting '{n}')"))
            }
        }
    }

    /// Add a property that is not there. False if the object does not take it.
    pub fn add(&mut self, mut o: Gc<Obj>, k: Key, flags: u8, v: Value) -> Res<bool> {
        if !k.is_index() {
            self.add_slot(o, k, flags, v);
            return Ok(true);
        }
        let i = k.as_index() as usize;
        if o.class == Class::Array && i >= o.len as usize {
            if o.has(FIXED) {
                return Ok(false);
            }
            o.len = i as u32 + 1;
        }
        if !o.has(SPARSE) {
            let n = o.elems.len();
            let near = i < 4096 || i < n * 2 + 4096 || (o.class == Class::Array && i < 1 << 25 && i + 1 < o.len as usize);
            if flags & ALL == ALL && near {
                if i >= o.elems.capacity() {
                    self.core.heap.since += i * 8 + 32;
                }
                if i == n {
                    o.elems.push(v);
                } else {
                    if i > n {
                        o.elems.resize(i + 1, EMPTY);
                    }
                    o.elems[i] = v;
                }
                if o.has(IS_PROTO) {
                    self.epoch += 1;
                }
                return Ok(true);
            }
            self.make_sparse(o);
        }
        self.add_slot(o, k, flags, v);
        Ok(true)
    }

    /// Move the elements into the shape, where each can have its own flags.
    pub fn make_sparse(&mut self, mut o: Gc<Obj>) {
        if o.has(SPARSE) {
            return;
        }
        let f = if o.has(FROZEN) { ENUMERABLE } else if o.has(SEALED) { WRITABLE | ENUMERABLE } else { ALL };
        o.flags = (o.flags | SPARSE) & !(FROZEN | SEALED);
        for i in 0..o.elems.len() {
            let v = o.elems[i];
            if !v.is_empty() {
                self.add_slot(o, Key::index(i as u32), f, v);
            }
        }
        o.elems = Vec::new();
    }

    /// Define a property without asking, on an object that is not exotic: for the engine's own use.
    pub fn put(&mut self, mut o: Gc<Obj>, k: Key, v: Value, flags: u8) {
        if k.is_index() {
            if !o.has(SPARSE) && flags & ALL == ALL {
                if let Some(x) = o.elems.get_mut(k.as_index() as usize) {
                    if !x.is_empty() {
                        *x = v;
                        return;
                    }
                }
            } else {
                self.make_sparse(o);
            }
        }
        match o.shape.find(k) {
            Some((i, f)) => {
                o.set_slot(i, v);
                if f != flags {
                    self.set_flags(o, i, flags);
                }
            }
            None => {
                let _ = self.add(o, k, flags, v);
            }
        }
    }
    pub fn put_name(&mut self, o: Gc<Obj>, name: &str, v: Value, flags: u8) {
        let k = self.core.intern_str(name);
        self.put(o, k, v, flags);
    }
    /// Define an accessor; what is not given stays as it is.
    pub fn put_accessor(&mut self, o: Gc<Obj>, k: Key, get: Option<Value>, set: Option<Value>, flags: u8) {
        if k.is_index() {
            self.make_sparse(o);
        }
        let old = o.shape.find(k).filter(|x| x.1 & ACCESSOR != 0).map(|x| o.slot(x.0).as_env());
        let mut e = self.core.heap.env(UNDEFINED, 2);
        e.set(0, get.unwrap_or_else(|| old.map_or(UNDEFINED, |e| e.get(0))));
        e.set(1, set.unwrap_or_else(|| old.map_or(UNDEFINED, |e| e.get(1))));
        self.put(o, k, Value::env(e), flags | ACCESSOR);
    }

    pub fn create(&mut self, o: Gc<Obj>, k: Key, v: Value) -> Res<bool> {
        if !o.has(EXOTIC | SPARSE | FROZEN) && o.has(EXTENSIBLE) && self.plain_own(o, k).is_none() {
            return self.add(o, k, ALL, v);
        }
        self.define(o, k, Desc::data(v, ALL))
    }
    pub fn create_or_throw(&mut self, o: Gc<Obj>, k: Key, v: Value) -> Res<()> {
        if !self.create(o, k, v)? { self.cannot_define(k) } else { Ok(()) }
    }
    #[cold]
    pub fn cannot_define(&mut self, k: Key) -> Res<()> {
        let n = self.core.text_of(k);
        self.type_err(&format!("Cannot redefine property: {n}"))
    }
    pub fn define_or_throw(&mut self, o: Gc<Obj>, k: Key, d: Desc) -> Res<()> {
        if !self.define(o, k, d)? { self.cannot_define(k) } else { Ok(()) }
    }

    /// `defineProperty`, with all its rules.
    pub fn define(&mut self, mut o: Gc<Obj>, k: Key, d: Desc) -> Res<bool> {
        if o.has(EXOTIC) {
            match o.class {
                Class::Proxy => return self.proxy_define(o, k, d),
                Class::Typed if k.is_index() || self.is_numeric(k) => {
                    if !k.is_index() || self.typed_get(o, k.as_index() as usize).is_none() {
                        return Ok(false);
                    }
                    let no = |h: u8, f: u8| d.has & h != 0 && d.flags & f == 0;
                    if no(HAS_CONFIGURABLE, CONFIGURABLE) || no(HAS_ENUMERABLE, ENUMERABLE) || no(HAS_WRITABLE, WRITABLE) || d.is_accessor() {
                        return Ok(false);
                    }
                    if d.has & HAS_VALUE != 0 {
                        self.typed_set(o, k.as_index() as usize, d.value)?;
                    }
                    return Ok(true);
                }
                Class::Namespace => return self.namespace_define(o, k, d),
                _ => {}
            }
        }
        if k == a::LENGTH && o.class == Class::Array {
            if d.is_accessor() || (d.has & HAS_CONFIGURABLE != 0 && d.flags & CONFIGURABLE != 0) || (d.has & HAS_ENUMERABLE != 0 && d.flags & ENUMERABLE != 0) {
                return Ok(false);
            }
            let mut ok = true;
            if d.has & HAS_VALUE != 0 {
                let n = self.array_length(d.value)?;
                if n != o.len as f64 || o.has(FIXED) {
                    if n != o.len as f64 && o.has(FIXED) {
                        return Ok(false);
                    }
                    ok = self.set_length(o, Value::num(n))?;
                }
            }
            if d.has & HAS_WRITABLE != 0 {
                if d.flags & WRITABLE == 0 {
                    o.flags |= FIXED;
                } else if o.has(FIXED) {
                    return Ok(false);
                }
            }
            return Ok(ok);
        }
        let Some(old) = (if o.has(EXOTIC) { self.get_own(o, k)? } else { self.plain_own(o, k) }) else {
            if !o.has(EXTENSIBLE) {
                return Ok(false);
            }
            if k.is_index() && o.class == Class::Array && k.as_index() >= o.len && o.has(FIXED) {
                return Ok(false);
            }
            if d.is_accessor() {
                if k.is_index() {
                    self.make_sparse(o);
                    if o.class == Class::Array {
                        o.len = o.len.max(k.as_index() + 1);
                    }
                }
                self.put_accessor(o, k, Some(d.get), Some(d.set), d.flags & (ENUMERABLE | CONFIGURABLE));
                return Ok(true);
            }
            return self.add(o, k, d.flags & ALL, d.value);
        };
        // What may change of a property that is there?
        let fixed = old.flags & CONFIGURABLE == 0;
        if fixed {
            if d.has & HAS_CONFIGURABLE != 0 && d.flags & CONFIGURABLE != 0 {
                return Ok(false);
            }
            if d.has & HAS_ENUMERABLE != 0 && (d.flags ^ old.flags) & ENUMERABLE != 0 {
                return Ok(false);
            }
            if (d.is_accessor() || d.is_data()) && d.is_accessor() != old.is_accessor() {
                return Ok(false);
            }
            if old.is_accessor() {
                if (d.has & HAS_GET != 0 && d.get != old.get) || (d.has & HAS_SET != 0 && d.set != old.set) {
                    return Ok(false);
                }
            } else if old.flags & WRITABLE == 0 {
                if d.has & HAS_WRITABLE != 0 && d.flags & WRITABLE != 0 {
                    return Ok(false);
                }
                if d.has & HAS_VALUE != 0 && !self.same_value(d.value, old.value) {
                    return Ok(false);
                }
            }
        }
        let mut flags = old.flags & (ENUMERABLE | CONFIGURABLE);
        for (h, f) in [(HAS_ENUMERABLE, ENUMERABLE), (HAS_CONFIGURABLE, CONFIGURABLE)] {
            if d.has & h != 0 {
                flags = flags & !f | d.flags & f;
            }
        }
        if o.class == Class::Arguments && k.is_index() {
            self.define_argument(o, k, &d);
        }
        if d.is_accessor() || (old.is_accessor() && !d.is_data()) {
            let get = if d.has & HAS_GET != 0 { d.get } else { old.get };
            let set = if d.has & HAS_SET != 0 { d.set } else { old.set };
            if k.is_index() {
                self.make_sparse(o);
            }
            self.put_accessor(o, k, Some(get), Some(set), flags);
            return Ok(true);
        }
        flags |= if d.has & HAS_WRITABLE != 0 { d.flags & WRITABLE } else { old.flags & WRITABLE };
        let v = if d.has & HAS_VALUE != 0 { d.value } else { old.value };
        if k.is_index() && !o.has(SPARSE) {
            if flags == old.flags {
                // The characters of a string object are not among its elements, and stay as they are.
                if let Some(e) = o.elems.get_mut(k.as_index() as usize) {
                    *e = v;
                }
                return Ok(true);
            }
            self.make_sparse(o);
        }
        self.put(o, k, v, flags);
        Ok(true)
    }
    fn define_argument(&mut self, o: Gc<Obj>, k: Key, d: &Desc) {
        if self.mapped(o, k).is_none() {
            return;
        }
        let m = o.args().unwrap();
        let i = k.as_index() as usize;
        let mut e = m.0;
        if d.is_accessor() {
            m.1[i] = u32::MAX;
            return;
        }
        let mut o = o;
        if d.has & HAS_VALUE != 0 {
            e.set(m.1[i] as usize, d.value);
        } else if !o.has(SPARSE) {
            o.elems[i] = e.get(m.1[i] as usize);
        }
        if d.has & HAS_WRITABLE != 0 && d.flags & WRITABLE == 0 {
            m.1[i] = u32::MAX;
        }
    }

    pub fn array_length(&mut self, v: Value) -> Res<f64> {
        let n = self.to_num(v)?;
        let m = self.to_num(v)?;
        if m != m.trunc() || !(0.0..=4294967295.0).contains(&m) || n != m {
            return self.range_err("Invalid array length");
        }
        Ok(n)
    }
    fn set_length(&mut self, mut o: Gc<Obj>, v: Value) -> Res<bool> {
        let n = self.array_length(v)? as u32;
        if o.has(FIXED) {
            return Ok(false);
        }
        if n >= o.len {
            o.len = n;
            return Ok(true);
        }
        if o.has(SPARSE) {
            let mut keys: Vec<u32> = o.shape.list().iter().filter(|e| e.0.is_index() && e.0.as_index() >= n).map(|e| e.0.as_index()).collect();
            keys.sort_unstable();
            for i in keys.into_iter().rev() {
                if !self.delete(o, Key::index(i))? {
                    o.len = i + 1;
                    return Ok(false);
                }
            }
        } else if (n as usize) < o.elems.len() {
            if o.has(SEALED | FROZEN) {
                return Ok(false);
            }
            o.elems.truncate(n as usize);
            if o.elems.capacity() > 64 && o.elems.len() * 4 < o.elems.capacity() {
                o.elems.shrink_to_fit();
            }
        }
        o.len = n;
        Ok(true)
    }

    // Deleting.

    pub fn delete(&mut self, mut o: Gc<Obj>, k: Key) -> Res<bool> {
        if o.has(EXOTIC) {
            match o.class {
                Class::Proxy => return self.proxy_delete(o, k),
                Class::Typed if k.is_index() => return Ok(self.typed_get(o, k.as_index() as usize).is_none()),
                Class::Typed if self.is_numeric(k) => return Ok(true),
                Class::Namespace if self.namespace_find(o, k).is_some() => return Ok(false),
                Class::Namespace => return Ok(self.namespace_own(o, k)?.is_none_or(|d| d.flags & CONFIGURABLE != 0)),
                Class::String if self.exotic_own(o, k)?.is_some() => return Ok(false),
                Class::Arguments if k.is_index() && self.mapped(o, k).is_some() => {
                    o.args().unwrap().1[k.as_index() as usize] = u32::MAX;
                }
                _ => {}
            }
        }
        if k.is_index() && !o.has(SPARSE) {
            let i = k.as_index() as usize;
            if o.elems.get(i).is_some_and(|x| !x.is_empty()) {
                if o.has(SEALED | FROZEN) {
                    return Ok(false);
                }
                if i + 1 == o.elems.len() {
                    o.elems.pop();
                } else {
                    o.elems[i] = EMPTY;
                }
            }
            return Ok(true);
        }
        if k == a::LENGTH && o.class == Class::Array {
            return Ok(false);
        }
        if let Some((i, f)) = o.shape.find(k) {
            if f & CONFIGURABLE == 0 {
                return Ok(false);
            }
            self.remove_slot(o, i);
        }
        Ok(true)
    }

    // The rest of what can be asked of an object.

    pub fn get_proto(&mut self, o: Gc<Obj>) -> Res<Option<Gc<Obj>>> {
        if o.class == Class::Proxy { self.proxy_get_proto(o) } else { Ok(o.proto()) }
    }
    pub fn set_proto(&mut self, mut o: Gc<Obj>, p: Option<Gc<Obj>>) -> Res<bool> {
        if o.class == Class::Proxy {
            return self.proxy_set_proto(o, p);
        }
        if o.proto() == p {
            return Ok(true);
        }
        if !o.has(EXTENSIBLE) || self.realm.proto(P::Object) == o || o.class == Class::Namespace {
            return Ok(false);
        }
        let mut q = p;
        while let Some(x) = q {
            if x == o {
                return Ok(false);
            }
            if x.class == Class::Proxy {
                break;
            }
            q = x.proto();
        }
        if o.has(IS_PROTO) {
            self.epoch += 1;
        }
        let root = self.root_shape(p);
        if o.shape.own {
            let mut s = self.own_shape(o);
            s.proto = p;
        } else {
            let mut s = root;
            for (k, f) in o.shape.list() {
                s = self.transition(s, k, f);
            }
            o.shape = s;
        }
        Ok(true)
    }
    pub fn is_extensible(&mut self, o: Gc<Obj>) -> Res<bool> {
        if o.class == Class::Proxy { self.proxy_is_extensible(o) } else { Ok(o.has(EXTENSIBLE)) }
    }
    pub fn prevent_extensions(&mut self, mut o: Gc<Obj>) -> Res<bool> {
        if o.class == Class::Proxy {
            return self.proxy_prevent_extensions(o);
        }
        if o.class == Class::Typed && self.typed_tracks(o) {
            return Ok(false);
        }
        o.flags &= !EXTENSIBLE;
        Ok(true)
    }
    /// Seal or freeze.
    pub fn harden(&mut self, mut o: Gc<Obj>, freeze: bool) -> Res<bool> {
        if !self.prevent_extensions(o)? {
            return Ok(false);
        }
        if o.has(EXOTIC) {
            for k in self.own_keys(o)? {
                let mut d = Desc { has: HAS_CONFIGURABLE, ..Desc::data(UNDEFINED, 0) };
                if freeze {
                    let Some(old) = self.get_own(o, k)? else { continue };
                    if !old.is_accessor() {
                        d.has |= HAS_WRITABLE;
                    }
                }
                self.define_or_throw(o, k, d)?;
            }
            return Ok(true);
        }
        if !o.has(SPARSE) {
            o.flags |= if freeze { FROZEN | SEALED } else { SEALED };
        }
        if freeze && o.class == Class::Array {
            o.flags |= FIXED;
        }
        // One that was stored by way of a site leaves the flag as it is.
        if o.has(LAZY_PROTO) && o.shape.find(a::PROTOTYPE).is_some_and(|x| o.slot(x.0).is_empty()) {
            self.lazy_proto(o);
        }
        let mut s = self.own_shape(o);
        for e in &mut s.table.as_mut().unwrap().entries {
            e.1 &= !CONFIGURABLE;
            if freeze && e.1 & ACCESSOR == 0 {
                e.1 &= !WRITABLE;
            }
        }
        Ok(true)
    }

    /// Indices in order, then names, then symbols. Private names are left out.
    pub fn own_keys(&mut self, o: Gc<Obj>) -> Res<Vec<Key>> {
        let mut out = Vec::new();
        match o.class {
            Class::Proxy => return self.proxy_own_keys(o),
            Class::Namespace => return Ok(self.namespace_keys(o)),
            Class::String => out.extend((0..o.prim().unwrap_or(UNDEFINED).as_str().len).map(Key::index)),
            Class::Typed => out.extend((0..self.typed_len(o).unwrap_or(0) as u32).map(Key::index)),
            _ => {}
        }
        out.extend(o.elems.iter().enumerate().filter(|e| !e.1.is_empty()).map(|e| Key::index(e.0 as u32)));
        let list = o.shape.list();
        let from = out.len();
        out.extend(list.iter().map(|e| e.0).filter(|k| k.is_index()));
        if out.len() > from {
            out.sort_unstable();
        }
        if o.class == Class::Array || o.class == Class::String {
            out.push(a::LENGTH);
        }
        let mut syms = Vec::new();
        for (k, _) in list {
            if k == Key::NONE || k.is_index() {
                continue;
            }
            let v = self.core.atoms.list[k.0 as usize];
            if v.is_str() {
                out.push(k);
            } else if !v.as_sym().private {
                syms.push(k);
            }
        }
        out.extend(syms);
        Ok(out)
    }

    /// The key as scripts see it.
    pub fn key_value(&mut self, k: Key) -> Value {
        if k.is_index() { self.num_text(Value::int(k.as_index() as i32)) } else { self.core.atoms.list[k.0 as usize] }
    }

    /// The keys that `for (k in o)` goes over.
    pub fn for_in_keys(&mut self, o: Gc<Obj>) -> Res<Vec<Key>> {
        let mut out = Vec::new();
        let mut seen: crate::atoms::QuickSet<Key> = Default::default();
        let mut at = Some(o);
        let mut first = true;
        while let Some(p) = at {
            // Prototypes mostly have nothing to list: no need to remember anything then.
            let next = self.get_proto(p)?;
            for k in self.own_keys(p)? {
                if self.core.is_symbol(k) {
                    continue;
                }
                let listed = if p.has(EXOTIC) || k.is_index() { self.get_own(p, k)?.map(|d| d.flags & ENUMERABLE != 0) } else { Some(p.shape.find(k).is_some_and(|x| x.1 & ENUMERABLE != 0)) };
                let Some(listed) = listed else { continue };
                if first {
                    if listed {
                        out.push(k);
                    }
                    if next.is_some() {
                        seen.insert(k);
                    }
                } else if seen.insert(k) && listed {
                    out.push(k);
                }
            }
            first = false;
            at = next;
        }
        Ok(out)
    }

    pub fn is_array(&mut self, v: Value) -> Res<bool> {
        let Some(mut o) = v.to_obj() else { return Ok(false) };
        while let Some(p) = o.proxy() {
            match p.0.to_obj() {
                Some(t) => o = t,
                None => return self.type_err("Cannot perform 'IsArray' on a proxy that has been revoked"),
            }
        }
        Ok(o.class == Class::Array)
    }
}
