//! The interpreter: one loop over instructions, which calls of JavaScript functions do not leave.

use crate::ast::BinOp;
use crate::atoms::*;
use crate::builtins::promise::PromiseData;
use crate::code::*;
use crate::heap::Heap;
use crate::jit::Back;
use crate::number;
use crate::object::Desc;
use crate::realm::P;
use crate::value::*;
use crate::vm::*;
use std::collections::VecDeque;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Start,
    Yielded,
    /// Waiting for a promise.
    Awaiting,
    Running,
    Done,
}

/// A function in the middle of its work: a generator, or an async function that waits.
pub struct Suspended {
    pub regs: Vec<Value>,
    pub ip: *const Op,
    pub func: Gc<Obj>,
    pub env: Value,
    pub new_target: Value,
    pub realm: Gc<crate::realm::Realm>,
    pub args: Option<Box<[Value]>>,
    pub state: State,
    /// What a generator told to return will return.
    pub forced: Value,
    /// Of an async function: the promise that the caller got.
    pub promise: Value,
    /// Of an async generator: what was asked of it, how, and the promises for that.
    pub queue: VecDeque<(u8, Value, Value)>,
    /// An async generator waits for the value to return with, not in its code.
    pub closing: u8,
}

impl Suspended {
    pub fn trace(&self, h: &mut Heap) {
        // Registers may hold what is no longer used.
        self.regs.iter().for_each(|v| h.mark_word(v.0));
        h.mark_obj(self.func);
        h.mark(self.env);
        h.mark(self.new_target);
        h.mark_realm(self.realm);
        self.args.iter().flatten().for_each(|&v| h.mark(v));
        h.mark(self.forced);
        h.mark(self.promise);
        for q in &self.queue {
            h.mark(q.1);
            h.mark(q.2);
        }
    }
}

const _: () = assert!(size_of::<Op>() == 8);

/// How generators are resumed.
pub const NEXT: u8 = 0;
pub const THROW: u8 = 1;
pub const RETURN: u8 = 2;

impl Vm {
    pub fn closure(&mut self, code: Rc<Code>, env: Value) -> Gc<Obj> {
        use crate::ast::FuncKind::*;
        let r = self.realm;
        let kind = code.func.kind;
        let (shape, mut flags) = match (code.is_async, code.is_gen) {
            (false, false) if code.ctor && kind == Normal => (r.fn_shapes[0], CONSTRUCTOR | LAZY_PROTO),
            (false, false) if code.ctor => (r.fn_shapes[1], CONSTRUCTOR | CLASS_CTOR),
            (false, false) => (r.fn_shapes[2], 0),
            (false, true) => (r.fn_shapes[3], LAZY_PROTO),
            (true, false) => (r.fn_shapes[4], 0),
            (true, true) => (r.fn_shapes[5], LAZY_PROTO),
        };
        if kind == DerivedCtor {
            flags |= DERIVED;
        }
        let name = code.func.name.get().copied().unwrap_or(a::EMPTY);
        code.name.set(name);
        let name = self.function_name(name);
        let len = code.func.length as i32;
        let mut o = self.core.heap.obj(Class::Function, shape, Data::Func(Box::new(Closure { code, env, realm: r, home: UNDEFINED, fields: UNDEFINED, made: None })));
        o.flags |= CALLABLE | flags;
        o.set_slot(0, Value::int(len));
        o.set_slot(1, name);
        o.set_slot(2, EMPTY);
        o
    }
    /// The `name` of a function that has this key.
    pub fn function_name(&mut self, k: Key) -> Value {
        let v = self.key_value(k);
        if !v.is_sym() {
            return v;
        }
        let about = v.as_sym().about;
        if v.as_sym().private {
            return about;
        }
        if !about.is_str() {
            return Value::str(self.empty);
        }
        let s = format!("[{}]", about.as_str());
        self.str(&s)
    }

    // What sites remember.

    /// A site of the function on top.
    pub(crate) fn site(&self, s: u16) -> *mut Site {
        // SAFETY: the compiler numbers the sites of a function, and the body lives with its frame.
        unsafe { (*(*self.frames[self.frames.len() - 1].body).sites.get()).as_mut_ptr().add(s as usize) }
    }

    /// Look up a property, and remember where it was.
    #[inline(never)]
    fn get_slow(&mut self, v: Value, site: *mut Site) -> Res {
        let s = unsafe { &mut *site };
        let k = s.key;
        if k == a::LENGTH || k.is_index() {
            return self.get_v(v, k);
        }
        let (start, prim) = match v.to_obj() {
            Some(o) => (o, false),
            None => match self.proto_of_prim(v) {
                Some(p) => (p, true),
                None => return self.get_v(v, k),
            },
        };
        // A place that sees objects of several shapes forgets one for the other each time, but
        // what was found for each shape is still known to the machine as a whole.
        let at = (start.shape.0 as usize >> 4 ^ k.0 as usize) % FOUND;
        if !prim {
            let f = self.found[at];
            if f.shape == start.shape.0 && f.key == k && f.epoch == self.epoch {
                let x = if f.holder.is_null() { start.slot(f.slot as usize) } else { Gc(f.holder).slot(f.slot as usize) };
                if !x.is_empty() {
                    s.kind = if f.holder.is_null() { 1 } else { 2 };
                    s.slot = f.slot;
                    s.epoch = f.epoch;
                    s.shape = f.shape;
                    s.holder = f.holder;
                    return Ok(x);
                }
            }
        }
        let mut p = start;
        // Nothing on the way that answers for properties by itself?
        let mut plain = !prim;
        loop {
            if p.has(EXOTIC) && (matches!(p.class, Class::Proxy | Class::Namespace | Class::Host) || (p.class == Class::Typed && self.is_numeric(k))) {
                return self.get_v(v, k);
            }
            plain &= !p.has(EXOTIC);
            if let Some((i, f)) = p.shape.find(k) {
                let x = p.slot(i);
                if x.is_empty() {
                    return Ok(self.lazy_proto(p));
                }
                let own = p == start && !prim;
                if plain && f & ACCESSOR == 0 {
                    self.found[at] = Found { shape: start.shape.0, holder: if own { std::ptr::null_mut() } else { p.0 }, key: k, epoch: self.epoch, slot: i as u32 };
                }
                if f & ACCESSOR == 0 || !own {
                    s.kind = match (own, f & ACCESSOR != 0) {
                        (true, _) => 1,
                        (_, true) => 6,
                        _ if prim => 7,
                        _ => 2,
                    };
                    if prim && s.kind == 6 {
                        s.kind = 0;
                    }
                    s.prim = v.tag() as u16;
                    s.slot = i as u32;
                    s.epoch = self.epoch;
                    s.shape = start.shape.0;
                    s.holder = if own { std::ptr::null_mut() } else { p.0 };
                }
                if f & ACCESSOR != 0 {
                    let g = x.as_env().get(0);
                    return if g.is_undef() { Ok(UNDEFINED) } else { self.call(g, v, &[]) };
                }
                return Ok(x);
            }
            match p.proto() {
                Some(q) => p = q,
                None => break,
            }
        }
        if !prim && !start.shape.own {
            s.kind = 5;
            s.epoch = self.epoch;
            s.shape = start.shape.0;
        }
        Ok(UNDEFINED)
    }
    #[inline(always)]
    pub(crate) fn get_site(&mut self, v: Value, is_obj: bool, site: *mut Site) -> Res {
        let s = unsafe { &*site };
        if is_obj {
            let o = v.as_obj();
            if o.shape.0 == s.shape {
                if s.kind == 1 {
                    let x = o.slot(s.slot as usize);
                    if !x.is_empty() {
                        return Ok(x);
                    }
                } else if s.epoch == self.epoch {
                    match s.kind {
                        2 => return Ok(Gc(s.holder).slot(s.slot as usize)),
                        5 => return Ok(UNDEFINED),
                        6 => {
                            let g = Gc(s.holder).slot(s.slot as usize).as_env().get(0);
                            return if g.is_undef() { Ok(UNDEFINED) } else { self.call(g, v, &[]) };
                        }
                        _ => {}
                    }
                }
            }
        } else if s.kind == 7 && s.epoch == self.epoch && s.prim as u64 == v.tag() {
            return Ok(Gc(s.holder).slot(s.slot as usize));
        }
        self.get_slow(v, site)
    }

    #[inline(always)]
    pub(crate) fn set_site(&mut self, t: Value, is_obj: bool, v: Value, site: *mut Site, strict: bool) -> Res<()> {
        let s = unsafe { &*site };
        if is_obj {
            let mut o = t.as_obj();
            if o.shape.0 == s.shape {
                if s.kind == 1 {
                    o.set_slot(s.slot as usize, v);
                    return Ok(());
                }
                if s.kind == 3 && s.epoch == self.epoch && o.flags & (EXTENSIBLE | IS_PROTO) == EXTENSIBLE {
                    let i = s.slot as usize;
                    if i >= o.cap as usize {
                        self.core.heap.since += i * 16;
                        o.reserve(i);
                    }
                    o.shape = Gc(s.next);
                    o.set_slot(i, v);
                    return Ok(());
                }
            }
        }
        self.set_slow(t, v, site, strict)
    }
    #[inline(never)]
    fn set_slow(&mut self, t: Value, v: Value, site: *mut Site, strict: bool) -> Res<()> {
        let s = unsafe { &mut *site };
        let k = s.key;
        if let Some(o) = t.to_obj().filter(|o| !o.has(EXOTIC) && k != a::LENGTH && !k.is_index()) {
            if let Some((i, f)) = o.shape.find(k) {
                if f & (WRITABLE | ACCESSOR) == WRITABLE && !o.slot(i).is_empty() {
                    *s = Site { kind: 1, slot: i as u32, shape: o.shape.0, ..Site::new(k) };
                    let mut o = o;
                    o.set_slot(i, v);
                    return Ok(());
                }
            } else if !o.shape.own && o.flags & (EXTENSIBLE | IS_PROTO) == EXTENSIBLE {
                // Nobody it inherits from has a say in it?
                let mut p = o.proto();
                let mut free = true;
                while let Some(q) = p {
                    if (q.has(EXOTIC) && q.class != Class::String) || q.shape.find(k).is_some_and(|x| x.1 & (WRITABLE | ACCESSOR) != WRITABLE) {
                        free = false;
                        break;
                    }
                    p = q.proto();
                }
                if free {
                    let before = o.shape;
                    self.add_slot(o, k, ALL, v);
                    if !o.shape.own {
                        *s = Site { kind: 3, slot: o.shape.count - 1, epoch: self.epoch, shape: before.0, next: o.shape.0, ..Site::new(k) };
                    }
                    return Ok(());
                }
            }
        }
        if !self.set_v(t, k, v)? && strict { self.cannot_set(t, k) } else { Ok(()) }
    }

    #[inline(never)]
    fn global_slow(&mut self, site: *mut Site, soft: bool) -> Res {
        let s = unsafe { &mut *site };
        let k = s.key;
        let r = self.realm;
        if let Some(&(i, _)) = r.lex_map.get(&k) {
            *s = Site { kind: 4, slot: i, epoch: self.epoch, ..Site::new(k) };
            let v = r.lex[i as usize];
            if v.is_empty() {
                let n = self.core.text_of(k);
                return self.ref_err(&format!("Cannot access '{n}' before initialization"));
            }
            return Ok(v);
        }
        let g = r.global;
        if !g.has(EXOTIC) {
            if let Some((i, f)) = g.shape.find(k) {
                if f & ACCESSOR == 0 {
                    *s = Site { kind: 1, slot: i as u32, epoch: self.epoch, shape: g.shape.0, ..Site::new(k) };
                    let v = g.slot(i);
                    return Ok(if v.is_empty() { self.lazy_proto(g) } else { v });
                }
            }
        }
        if !self.has(g, k)? {
            if soft {
                return Ok(UNDEFINED);
            }
            let n = self.core.text_of(k);
            return self.ref_err(&format!("{n} is not defined"));
        }
        self.get(g, k)
    }
    fn set_global(&mut self, v: Value, site: *mut Site, strict: bool) -> Res<()> {
        let s = unsafe { &mut *site };
        let k = s.key;
        let mut r = self.realm;
        if let Some(&(i, constant)) = r.lex_map.get(&k) {
            if r.lex[i as usize].is_empty() {
                let n = self.core.text_of(k);
                return self.ref_err(&format!("Cannot access '{n}' before initialization"));
            }
            if constant {
                return self.type_err("Assignment to constant variable.");
            }
            r.lex[i as usize] = v;
            *s = Site { kind: 4, slot: i, epoch: self.epoch, ..Site::new(k) };
            return Ok(());
        }
        let mut g = r.global;
        if let Some((i, f)) = g.shape.find(k).filter(|_| !g.has(EXOTIC)) {
            if f & (WRITABLE | ACCESSOR) == WRITABLE {
                *s = Site { kind: 1, slot: i as u32, epoch: self.epoch, shape: g.shape.0, ..Site::new(k) };
                g.set_slot(i, v);
                return Ok(());
            }
        }
        if strict && !self.has(g, k)? {
            let n = self.core.text_of(k);
            return self.ref_err(&format!("{n} is not defined"));
        }
        if !self.set(g, k, v)? && strict { self.cannot_set(Value::obj(g), k) } else { Ok(()) }
    }

    /// `o[i]` where the quick way does not apply.
    #[inline(never)]
    pub fn get_elem(&mut self, o: Value, i: Value) -> Res {
        if o.is_nullish() {
            let (n, w) = (self.describe(i), self.describe(o));
            return self.type_err(&format!("Cannot read properties of {w} (reading '{n}')"));
        }
        if i.is_int() && i.as_int() >= 0 {
            let n = i.as_int() as usize;
            if o.is_str() && n < o.as_str().len() {
                return Ok(self.char(o.as_str().chars().at(n)));
            }
            if o.is_obj() && o.as_obj().class == Class::Typed {
                return Ok(self.typed_get(o.as_obj(), n).unwrap_or(UNDEFINED));
            }
        }
        let k = self.to_key(i)?;
        self.get_v(o, k)
    }
    #[inline(never)]
    pub fn set_elem(&mut self, o: Value, i: Value, v: Value, strict: bool) -> Res<()> {
        if let (Some(mut p), true) = (o.to_obj(), i.is_int() && i.as_int() >= 0) {
            let n = i.as_int() as usize;
            if p.class == Class::Typed {
                return self.typed_set(p, n, v);
            }
            if p.class == Class::Array && n == p.elems.len() && n == p.len as usize && p.flags & (EXTENSIBLE | SPARSE | FIXED | IS_PROTO) == EXTENSIBLE && self.realm.plain_array_proto(p.proto()) {
                if n == p.elems.capacity() {
                    self.core.heap.since += n * 8 + 32;
                }
                p.elems.push(v);
                p.len = n as u32 + 1;
                return Ok(());
            }
        }
        if o.is_nullish() {
            let (n, w) = (self.describe(i), self.describe(o));
            return self.type_err(&format!("Cannot set properties of {w} (setting '{n}')"));
        }
        let k = self.to_key(i)?;
        if !self.set_v(o, k, v)? && strict { self.cannot_set(o, k) } else { Ok(()) }
    }

    /// The name of what was called, from the code before the call.
    #[cold]
    pub(crate) fn not_a_function(&mut self, base: R, v: Value, what: &str) -> Value {
        let f = self.frames.last().unwrap();
        let body = unsafe { &*f.body };
        let at = unsafe { f.ip.offset_from(body.ops.as_ptr()) } as usize;
        let sites = unsafe { &*body.sites.get() };
        let mut name = None;
        for op in body.ops[..at.saturating_sub(1)].iter().rev().take(200) {
            match *op {
                Op::GetMethod(d, _, s) | Op::GetProp(d, _, s) | Op::GetGlobal(d, s) if d == base => name = Some(sites[s as usize].key),
                Op::GetElemMethod(d, ..) | Op::Move(d, _) | Op::GetEnv(d, ..) | Op::GetUp(d, ..) if d == base => {}
                _ => continue,
            }
            break;
        }
        let n = match name {
            Some(k) => self.core.text_of(k),
            None => self.show(v),
        };
        self.error(P::TypeError, &format!("{n} is not a {what}"))
    }

    // Private names.

    fn private_missing<T>(&mut self, k: Value, how: &str) -> Res<T> {
        let n = self.core.text_of(k.as_sym().key);
        self.type_err(&format!("Cannot {how} private member {n} from an object whose class did not declare it"))
    }
    fn get_private(&mut self, o: Value, k: Value) -> Res {
        let Some((o, (i, f))) = o.to_obj().and_then(|o| Some((o, o.shape.find(k.as_sym().key)?))) else { return self.private_missing(k, "read") };
        let v = o.slot(i);
        if f & ACCESSOR == 0 {
            return Ok(v);
        }
        let g = v.as_env().get(0);
        if g.is_undef() {
            let n = self.core.text_of(k.as_sym().key);
            return self.type_err(&format!("'{n}' was defined without a getter"));
        }
        self.call(g, Value::obj(o), &[])
    }
    fn set_private(&mut self, o: Value, k: Value, v: Value) -> Res<()> {
        let Some((mut o, (i, f))) = o.to_obj().and_then(|o| Some((o, o.shape.find(k.as_sym().key)?))) else { return self.private_missing(k, "write") };
        if f & ACCESSOR != 0 {
            let s = o.slot(i).as_env().get(1);
            if s.is_undef() {
                let n = self.core.text_of(k.as_sym().key);
                return self.type_err(&format!("'{n}' was defined without a setter"));
            }
            self.call(s, Value::obj(o), &[v])?;
        } else if f & WRITABLE == 0 {
            let n = self.core.text_of(k.as_sym().key);
            return self.type_err(&format!("Private method '{n}' is not writable"));
        } else {
            o.set_slot(i, v);
        }
        Ok(())
    }
    fn def_private(&mut self, o: Value, k: Value, v: Value, flags: u8) -> Res<()> {
        let (o, k) = (o.as_obj(), k.as_sym().key);
        if o.shape.find(k).is_some() {
            let n = self.core.text_of(k);
            return self.type_err(&format!("Cannot initialize {n} twice on the same object"));
        }
        self.add_slot(o, k, flags, v);
        Ok(())
    }
    fn def_private_accessor(&mut self, o: Value, k: Value, f: Value, setter: bool) -> Res<()> {
        let (o, k) = (o.as_obj(), k.as_sym().key);
        if let Some((i, fl)) = o.shape.find(k) {
            let mut e = o.slot(i).as_env();
            if fl & ACCESSOR != 0 && e.get(setter as usize).is_undef() {
                e.set(setter as usize, f);
                return Ok(());
            }
            let n = self.core.text_of(k);
            return self.type_err(&format!("Cannot initialize {n} twice on the same object"));
        }
        let mut e = self.core.heap.env(UNDEFINED, 2);
        e.set(setter as usize, f);
        self.add_slot(o, k, ACCESSOR, Value::env(e));
        Ok(())
    }

    // Classes.

    fn make_class(&mut self, base: *mut Value, parent: Value, ctor: Value) -> Res<()> {
        let (proto_parent, ctor_parent) = if parent.is_empty() {
            (Some(self.realm.proto(P::Object)), None)
        } else if parent.is_null() {
            (None, None)
        } else {
            if !parent.is_ctor() {
                let s = self.show(parent);
                return self.type_err(&format!("Class extends value {s} is not a constructor or null"));
            }
            let p = self.get(parent.as_obj(), a::PROTOTYPE)?;
            if !p.is_obj() && !p.is_null() {
                return self.type_err("Class extends value does not have valid prototype property");
            }
            (p.to_obj(), parent.to_obj())
        };
        let proto = self.object_of(Class::Object, proto_parent, Data::None);
        let mut f = ctor.as_obj();
        f.flags |= CLASS_CTOR;
        if !parent.is_empty() {
            f.flags |= DERIVED;
        }
        if ctor_parent.is_some() {
            self.set_proto(f, ctor_parent)?;
        }
        f.set_slot(2, Value::obj(proto));
        if let Some(c) = f.closure() {
            c.home = Value::obj(proto);
        }
        self.put(proto, a::CONSTRUCTOR, ctor, HIDDEN);
        unsafe {
            *base = ctor;
            *base.add(1) = Value::obj(proto);
        }
        Ok(())
    }

    fn set_fn_name(&mut self, f: Value, k: Value, prefix: u16) -> Res<()> {
        let Some(mut o) = f.to_obj() else { return Ok(()) };
        let key = self.to_key(k)?;
        let mut n = self.function_name(key);
        if prefix > 0 {
            let p = self.str(if prefix == 1 { "get " } else { "set " });
            n = self.concat(p.as_str(), n.as_str())?;
        }
        if let Some((1, _)) = o.shape.find(a::NAME) {
            // A class may have a static method called `name`.
            if o.slot(1).is_str() {
                o.set_slot(1, n);
            }
        }
        if let Some(c) = o.closure() {
            c.code.name.set(key);
        }
        Ok(())
    }

    // Iteration.

    /// Is iterating an array just going over its elements?
    fn plain_iteration(&mut self, o: Gc<Obj>) -> bool {
        let r = self.realm;
        if o.class != Class::Array || o.proto() != Some(r.proto(P::Array)) || (o.shape != r.array_shape && o.shape.find(sym::ITERATOR).is_some()) {
            return false;
        }
        let find = |p: Gc<Obj>, k: Key| p.shape.find(k).map(|x| p.slot(x.0));
        find(r.proto(P::Array), sym::ITERATOR) == Some(r.array_values) && find(r.proto(P::ArrayIterator), a::NEXT) == Some(r.array_next)
    }
    /// Put an iterator into three registers.
    pub fn start_iter(&mut self, it: *mut Value, v: Value) -> Res<()> {
        if let Some(o) = v.to_obj() {
            if self.plain_iteration(o) {
                unsafe {
                    *it = v;
                    *it.add(1) = EMPTY;
                    *it.add(2) = Value::int(0);
                }
                return Ok(());
            }
        }
        let f = self.get_v(v, sym::ITERATOR)?;
        if !f.is_callable() {
            let s = self.show(v);
            return self.type_err(&format!("{s} is not iterable"));
        }
        let i = self.call(f, v, &[])?;
        if !i.is_obj() {
            return self.type_err("Result of the Symbol.iterator method is not an object");
        }
        let next = self.get_v(i, a::NEXT)?;
        unsafe {
            *it = i;
            *it.add(1) = next;
            *it.add(2) = FALSE;
        }
        Ok(())
    }
    /// The next value of an iterator, or nothing at its end.
    #[inline]
    pub fn step_iter(&mut self, it: *mut Value) -> Res<Option<Value>> {
        let (i, next) = unsafe { (*it, *it.add(1)) };
        if next.is_empty() {
            let at = unsafe { *it.add(2) };
            if !at.is_int() {
                return Ok(None);
            }
            let (o, n) = (i.as_obj(), at.as_int() as usize);
            if n >= o.len as usize {
                unsafe { *it.add(2) = UNDEFINED };
                return Ok(None);
            }
            unsafe { *it.add(2) = Value::int(n as i32 + 1) };
            return match o.elems.get(n) {
                Some(&v) if !v.is_empty() => Ok(Some(v)),
                _ => self.get(o, Key::index(n as u32)).map(Some),
            };
        }
        if unsafe { *it.add(2) } == TRUE {
            return Ok(None);
        }
        // If anything goes wrong in here, the iterator is not to be closed.
        unsafe { *it.add(2) = TRUE };
        let r = self.call(next, i, &[])?;
        let v = self.iter_result(r)?;
        if v.is_some() {
            unsafe { *it.add(2) = FALSE };
        }
        Ok(v)
    }
    /// Take `{value, done}` apart.
    pub fn iter_result(&mut self, r: Value) -> Res<Option<Value>> {
        let Some(o) = r.to_obj() else {
            let s = self.show(r);
            return self.type_err(&format!("Iterator result {s} is not an object"));
        };
        if o.shape == self.realm.iter_shape {
            return Ok(if self.truthy(o.slot(1)) { None } else { Some(o.slot(0)) });
        }
        let d = self.get(o, a::DONE)?;
        if self.truthy(d) { Ok(None) } else { self.get(o, a::VALUE).map(Some) }
    }
    pub fn close_iter(&mut self, it: *mut Value) -> Res<()> {
        let (i, next, done) = unsafe { (*it, *it.add(1), *it.add(2)) };
        if next.is_empty() || done == TRUE {
            return Ok(());
        }
        unsafe { *it.add(2) = TRUE };
        self.close_iterator(i)
    }
    pub fn close_iterator(&mut self, i: Value) -> Res<()> {
        if let Some(f) = self.method(i, a::RETURN)? {
            let r = self.call(f, i, &[])?;
            if !r.is_obj() {
                return self.type_err("Iterator result is not an object");
            }
        }
        Ok(())
    }
    pub fn result_object(&mut self, value: Value, done: bool) -> Value {
        let s = self.realm.iter_shape;
        let mut o = self.core.heap.obj(Class::Object, s, Data::None);
        o.set_slot(0, value);
        o.set_slot(1, Value::bool(done));
        Value::obj(o)
    }
    /// All values of an iterable, one after the other.
    pub fn iterate(&mut self, v: Value, mut f: impl FnMut(&mut Vm, Value) -> Res<()>) -> Res<()> {
        let mut it = crate::heap::List::from(vec![UNDEFINED; 3]);
        let p = it.as_mut_ptr();
        self.start_iter(p, v)?;
        while let Some(x) = self.step_iter(p)? {
            if let Err(e) = f(self, x) {
                let _ = self.close_iter(p);
                return Err(e);
            }
        }
        Ok(())
    }

    // Generators and async functions.

    /// Put away the running function.
    fn put_away(&mut self, state: State) -> Suspended {
        let f = self.frames.last_mut().unwrap();
        let n = unsafe { (*f.body).nregs } as usize;
        let regs = unsafe { std::slice::from_raw_parts(f.regs, n) }.to_vec();
        self.core.heap.since += 200 + n * 8;
        Suspended {
            regs,
            ip: f.ip,
            func: f.func,
            env: f.env,
            new_target: f.new_target,
            realm: f.realm,
            args: f.args.take(),
            state,
            forced: UNDEFINED,
            promise: UNDEFINED,
            queue: VecDeque::new(),
            closing: 0,
        }
    }

    /// Go on with a function where it stopped. `signal` tells why it stopped again.
    pub fn resume(&mut self, g: Gc<Obj>, mode: u8, v: Value) -> Res {
        self.deeper()?;
        let s = g.gener().expect("something suspended");
        let at = self.top;
        if self.frames.len() >= 11_000 || !self.room(s.regs.len()) {
            return self.overflow();
        }
        unsafe { std::ptr::copy_nonoverlapping(s.regs.as_ptr(), at, s.regs.len()) };
        s.state = State::Running;
        let code: &Code = unsafe { &*Rc::as_ptr(&s.func.closure().unwrap().code) };
        let body = code.body.get().expect("a function that ran");
        let realm = self.realm;
        self.frames.push(Frame { func: s.func, code, body, ip: s.ip, regs: at, env: s.env, new_target: s.new_target, realm: s.realm, ret: 0, flags: ENTRY, args: s.args.take(), coro: Some(g), native: self.jit.stub });
        self.realm = s.realm;
        self.top = unsafe { at.add(s.regs.len()) };
        s.regs = Vec::new();
        let mut err = None;
        match unsafe { *s.ip.sub(1) } {
            Op::Yield(d, _) | Op::Await(d, _) => match mode {
                NEXT => unsafe { *at.add(d as usize) = v },
                THROW => err = Some(v),
                _ => {
                    s.forced = v;
                    err = Some(FORCED);
                }
            },
            Op::StarYield(b) => unsafe {
                *at.add(b as usize + 3) = v;
                *at.add(b as usize + 4) = Value::int(mode as i32);
            },
            _ => {}
        }
        let r = self.run(err);
        self.top = at;
        self.realm = realm;
        r
    }

    /// The function on top stops for now, and the interpreter gives a value to who resumed it.
    fn suspend(&mut self, state: State) {
        let mut s = self.put_away(state);
        let f = self.pop_frame();
        let old = f.coro.unwrap().gener().unwrap();
        s.promise = old.promise;
        s.forced = old.forced;
        s.queue = std::mem::take(&mut old.queue);
        *old = s;
    }

    /// An async function waits for the first time: its caller gets a promise.
    fn first_wait(&mut self, v: Value) -> Value {
        let realm = self.frames.last().unwrap().realm;
        self.realm = realm;
        let mut s = self.put_away(State::Awaiting);
        let p = self.new_promise();
        s.promise = Value::obj(p);
        let g = self.object_of(Class::Generator, None, Data::Gen(Box::new(s)));
        self.await_value(g, v);
        Value::obj(p)
    }

    /// Leave the function on top with a value. What it gives to the caller, if that is Rust.
    fn leave(&mut self, mut v: Value) -> Option<Value> {
        let f = self.frames.last().unwrap();
        let (flags, realm, ret, coro) = (f.flags, f.realm, f.ret, f.coro);
        if flags & NEW != 0 && !v.is_obj() {
            v = unsafe { *f.regs };
        }
        let code = unsafe { &*f.code };
        self.drop_frame();
        if code.is_async && !code.is_gen && coro.is_none() {
            let was = std::mem::replace(&mut self.realm, realm);
            let p = self.new_promise();
            self.resolve_promise(p, v);
            v = Value::obj(p);
            self.realm = was;
        }
        if flags & ENTRY != 0 {
            self.signal = Signal::Return;
            return Some(v);
        }
        let to = self.frames.last().unwrap().regs;
        unsafe { *to.add(ret as usize) = v };
        None
    }

    /// Find who catches an exception. Ok(None): the function on top goes on. Ok(Some): the
    /// interpreter is done after all.
    fn unwind(&mut self, err: Value) -> Res<Option<Value>> {
        loop {
            let f = self.frames.last_mut().unwrap();
            let body = unsafe { &*f.body };
            // A loop that is stopped at the start of the function is before its first instruction.
            let at = (unsafe { f.ip.offset_from(body.ops.as_ptr()) } as u32).wrapping_sub(1);
            if !self.stopping {
                if let Some(h) = body.handlers.iter().find(|h| h.from <= at && at < h.to && (!h.user || err != FORCED)) {
                    f.ip = unsafe { body.ops.as_ptr().add(h.target as usize) };
                    f.native = self.jit.stub;
                    unsafe { *f.regs.add(h.reg as usize) = err };
                    self.top = unsafe { f.regs.add(body.nregs as usize) };
                    self.realm = f.realm;
                    return Ok(None);
                }
            }
            if err == FORCED {
                let v = f.coro.unwrap().gener().unwrap().forced;
                return Ok(self.leave(v));
            }
            let code = unsafe { &*f.code };
            if code.is_async && !code.is_gen && f.coro.is_none() && !self.stopping {
                let (ret, entry) = (f.ret, f.flags & ENTRY != 0);
                self.realm = f.realm;
                let p = self.new_promise();
                self.reject_promise(p, err);
                self.pop_frame();
                if entry {
                    self.signal = Signal::Return;
                    return Ok(Some(Value::obj(p)));
                }
                unsafe { *self.frames.last().unwrap().regs.add(ret as usize) = Value::obj(p) };
                return Ok(None);
            }
            let f = self.pop_frame();
            if f.flags & ENTRY != 0 {
                return Err(err);
            }
        }
    }

    /// `yield*`: pass what was sent on to the inner iterator. False: it cannot take a return.
    fn star_call(&mut self, b: *mut Value) -> Res<bool> {
        let (it, next, v, mode) = unsafe { (*b, *b.add(1), *b.add(3), (*b.add(4)).as_int()) };
        let r = match mode as u8 {
            NEXT if next.is_empty() => {
                // An array, gone over the quick way.
                match self.step_iter(b)? {
                    Some(v) => self.result_object(v, false),
                    None => self.result_object(UNDEFINED, true),
                }
            }
            NEXT => self.call(next, it, &[v])?,
            THROW => {
                let f = if next.is_empty() { None } else { self.method(it, a::THROW)? };
                match f {
                    Some(f) => self.call(f, it, &[v])?,
                    None => {
                        if !next.is_empty() {
                            self.close_iterator(it)?;
                        }
                        return self.type_err("The iterator does not provide a 'throw' method");
                    }
                }
            }
            _ => {
                let f = if next.is_empty() { None } else { self.method(it, a::RETURN)? };
                match f {
                    Some(f) => self.call(f, it, &[v])?,
                    None => {
                        unsafe { *b.add(5) = v };
                        return Ok(false);
                    }
                }
            }
        };
        unsafe { *b.add(5) = r };
        Ok(true)
    }

    // Odds and ends that instructions need.

    /// `f.apply(x, list)` or `f.call(x, ..)` of a function written in JavaScript, when `apply` and
    /// `call` are the ones the engine made: put `f`, `x` and the arguments where those of a call
    /// lie, so that the interpreter calls `f` itself and need not start anew inside a function
    /// written in Rust. Gives how many arguments there are now, or nothing if the general way
    /// has to see to it; nothing was changed then.
    ///
    /// # Safety
    /// `at` is a place on the stack of this machine where a function, `this` and `n` arguments
    /// of a call lie. More arguments than that are written only below `limit`, the end of the
    /// stack less a margin, and what lies above the arguments of a call is in use by nobody.
    #[inline(never)]
    pub(crate) unsafe fn forward(&mut self, at: *mut Value, n: usize, apply: bool) -> Option<usize> {
        unsafe {
            let target = *at.add(1);
            if !matches!(target.to_obj()?.data, Data::Func(_)) {
                return None;
            }
            let this = if n >= 1 { *at.add(2) } else { UNDEFINED };
            let m = if !apply {
                let m = n.saturating_sub(1);
                std::ptr::copy(at.add(3), at.add(2), m);
                m
            } else {
                let list = if n >= 2 { *at.add(3) } else { UNDEFINED };
                if list.is_nullish() {
                    0
                } else {
                    // A list whose elements are all there to be copied: an array, or `arguments`
                    // as it was made. Whatever else it is may run code when it is read.
                    let l = list.to_obj()?;
                    let plain = match l.class {
                        Class::Array => !l.has(SPARSE) && l.elems.len() == l.len as usize,
                        Class::Arguments => {
                            !l.has(EXOTIC | SPARSE)
                                && (l.shape == self.realm.args_callee_shape || matches!(l.shape.find(a::LENGTH), Some((0, f)) if f & ACCESSOR == 0))
                                && l.slot(0) == Value::int(l.elems.len() as i32)
                        }
                        _ => false,
                    };
                    let m = l.elems.len();
                    if !plain || l.elems.contains(&EMPTY) || at.wrapping_add(2 + m) > self.limit {
                        return None;
                    }
                    std::ptr::copy_nonoverlapping(l.elems.as_ptr(), at.add(2), m);
                    m
                }
            };
            *at = target;
            *at.add(1) = this;
            Some(m)
        }
    }

    pub(crate) fn make_arguments(&mut self, env: Value) -> Value {
        let f = self.frames.last_mut().unwrap();
        // Nobody else asks for them, but for rest parameters.
        let last = unsafe { &*f.code }.func.rest.is_none();
        let args: Vec<Value> = if last { f.args.take().unwrap_or_default().into_vec() } else { f.args.as_deref().unwrap_or(&[]).to_vec() };
        let (func, body, strict) = (f.func, unsafe { &*f.body }, unsafe { (*f.code).strict || !(*f.code).simple() });
        let n = args.len();
        let mapped = body.mapped.as_ref().filter(|_| env.is_env()).map(|m| m.iter().take(n).copied().collect::<Vec<u32>>());
        let shape = self.realm.args_shape;
        let mut o = self.core.heap.obj(Class::Arguments, shape, Data::None);
        o.set_slot(0, Value::int(n as i32));
        o.set_slot(1, self.realm.array_values);
        o.elems = args;
        if strict {
            let t = self.realm.thrower;
            self.put_accessor(o, a::CALLEE_, Some(t), Some(t), 0);
        } else {
            // What adding `callee` leads to, known beforehand.
            o.shape = self.realm.args_callee_shape;
            o.set_slot(2, Value::obj(func));
        }
        if let Some(m) = mapped {
            o.data = Data::Args(Box::new((env.as_env(), m)));
            o.flags |= EXOTIC;
        }
        Value::obj(o)
    }

    fn template(&mut self, body: &Body, i: u32) -> Value {
        let (quasis, cell) = &body.templates[i as usize];
        if !cell.get().is_undef() {
            return cell.get();
        }
        let list = &self.core.atoms.list;
        let raw: Vec<Value> = quasis.iter().map(|q| list[q.raw.0 as usize]).collect();
        let cooked: Vec<Value> = quasis.iter().map(|q| q.cooked.map_or(UNDEFINED, |k| list[k.0 as usize])).collect();
        let raw = self.array(raw);
        let _ = self.harden(raw, true);
        let o = self.array(cooked);
        self.put(o, a::RAW, Value::obj(raw), 0);
        let _ = self.harden(o, true);
        cell.set(Value::obj(o));
        Value::obj(o)
    }

    /// Copy the own properties that can be listed, except some.
    pub fn copy_props(&mut self, to: Gc<Obj>, from: Value, except: &[Key]) -> Res<()> {
        if from.is_nullish() {
            return Ok(());
        }
        let o = self.to_object(from)?;
        for k in self.own_keys(o)? {
            if except.contains(&k) {
                continue;
            }
            if o.has(EXOTIC) {
                if self.get_own(o, k)?.is_none_or(|d| d.flags & ENUMERABLE == 0) {
                    continue;
                }
            } else if self.plain_own(o, k).is_none_or(|d| d.flags & ENUMERABLE == 0) {
                continue;
            }
            let v = self.get(o, k)?;
            self.create(to, k, v)?;
        }
        Ok(())
    }

    pub(crate) fn cross_check(&mut self, r: Value, this: Value) -> Res {
        if r.is_obj() {
            return Ok(r);
        }
        if !r.is_undef() {
            return self.type_err("Derived constructors may only return object or undefined");
        }
        if this.is_empty() { self.no_this() } else { Ok(this) }
    }
    #[cold]
    fn no_this(&mut self) -> Res {
        self.ref_err("Must call super constructor in derived class before accessing 'this' or returning from derived constructor")
    }

    /// Run the function on top until it is done.
    pub fn run(&mut self, start: Option<Value>) -> Res {
        self.steps::<false>(start)
    }
    /// Do the one instruction that the function on top is at, for its machine code: one that does not
    /// start another function in this loop, or leave this one.
    pub(crate) fn run_one(&mut self) -> Res {
        self.steps::<true>(None)
    }

    fn steps<const ONE: bool>(&mut self, start: Option<Value>) -> Res {
        let mut fp: *mut Frame;
        let mut regs: *mut Value;
        let mut ip: *const Op;
        let mut body: &'static Body;
        let mut sites: *mut Site;
        let mut pending = start;
        // Machine code to go on in, and the value it waits for. Whoever goes on with a frame looks
        // whether there is any: the interpreter must not run a frame that its machine code waits in.
        let mut native: Option<(*const u8, Value)> = None;
        let mut stepped = false;

        macro_rules! load {
            () => {
                fp = unsafe { self.frames.as_mut_ptr().add(self.frames.len() - 1) };
                unsafe {
                    regs = (*fp).regs;
                    ip = (*fp).ip;
                    body = &*(*fp).body;
                    sites = (*body.sites.get()).as_mut_ptr();
                }
            };
        }
        // Registers. The compiler hands out no more of them than there is room for.
        macro_rules! r {
            ($i:expr) => {
                *unsafe { &mut *regs.add($i as usize) }
            };
        }
        load!();
        let mut entered = !ONE && start.is_none();
        loop {
            let err: Value = 'op: {
                if let Some(e) = pending.take() {
                    break 'op e;
                }
                if native.is_some() {
                    break 'op UNDEFINED;
                }
                // Go on in the machine code of the function, if it has some or has run hot. Else count.
                macro_rules! warm {
                    () => {{
                        let h = body.heat.get();
                        if h == 0 {
                            native = self.hot(unsafe { &*(*fp).code }, body, ip).map(|at| (at, UNDEFINED));
                            if native.is_some() {
                                break 'op UNDEFINED;
                            }
                        } else {
                            body.heat.set(h - 1);
                        }
                    }};
                }
                if std::mem::take(&mut entered) {
                    warm!();
                }
                // Something that may throw, or look at where the machine is.
                macro_rules! t {
                    ($e:expr) => {{
                        unsafe { (*fp).ip = ip };
                        #[allow(unused_unsafe)]
                        match unsafe { $e } {
                            Ok(v) => v,
                            Err(e) => break 'op e,
                        }
                    }};
                }
                macro_rules! jump {
                    ($o:expr) => {
                        ip = unsafe { ip.offset($o as isize) }
                    };
                }
                // Is the value in a register a small integer, or an object? Its kind is read by
                // itself, so that the processor compares it where it lies and the value need not
                // be taken apart.
                //
                // Sound: `regs` points at registers of this frame, each a `Value` of eight bytes
                // of which `KIND_AT` names the two that hold the kind, and the compiler names no
                // register past those the frame has.
                macro_rules! kind {
                    ($i:expr) => {
                        unsafe { (regs.add($i as usize) as *const u16).add(KIND_AT).read() }
                    };
                }
                // Arithmetic on two registers ($y is a register), or a register and a small
                // number written in the instruction ($n).
                macro_rules! math {
                    ($d:ident, $x:ident, reg $y:ident, $op:tt, $check:ident, $slow:expr) => {{
                        if kind!($x) == KIND_INT && kind!($y) == KIND_INT {
                            let (a, b) = (r!($x).as_int(), r!($y).as_int());
                            r!($d) = match a.$check(b) {
                                Some(n) => Value::int(n),
                                None => Value::double(a as f64 $op b as f64),
                            };
                        } else {
                            math!(@slow $d, r!($x), r!($y), $op, $slow)
                        }
                    }};
                    ($d:ident, $x:ident, int $n:ident, $op:tt, $check:ident, $slow:expr) => {{
                        if kind!($x) == KIND_INT {
                            let (a, b) = (r!($x).as_int(), $n as i32);
                            r!($d) = match a.$check(b) {
                                Some(n) => Value::int(n),
                                None => Value::double(a as f64 $op b as f64),
                            };
                        } else {
                            math!(@slow $d, r!($x), Value::int($n as i32), $op, $slow)
                        }
                    }};
                    (@slow $d:ident, $a:expr, $b:expr, $op:tt, $slow:expr) => {{
                        let (x, y) = ($a, $b);
                        if x.is_double() && y.is_double() {
                            r!($d) = Value::double(f64::from_bits(x.0) $op f64::from_bits(y.0));
                        } else if x.is_num() && y.is_num() {
                            r!($d) = Value::double(x.as_num() $op y.as_num());
                        } else {
                            let v = t!($slow(self, x, y));
                            r!($d) = v;
                        }
                    }};
                }
                macro_rules! bits {
                    ($d:ident, $p:ident, reg $q:ident, $op:expr, |$x:ident, $y:ident| $e:expr) => {{
                        if kind!($p) == KIND_INT && kind!($q) == KIND_INT {
                            let ($x, $y) = (r!($p).as_int(), r!($q).as_int());
                            r!($d) = Value::int($e);
                        } else {
                            bits!(@slow $d, r!($p), r!($q), $op, |$x, $y| $e)
                        }
                    }};
                    ($d:ident, $p:ident, int $n:ident, $op:expr, |$x:ident, $y:ident| $e:expr) => {{
                        if kind!($p) == KIND_INT {
                            let ($x, $y) = (r!($p).as_int(), $n as i32);
                            r!($d) = Value::int($e);
                        } else {
                            bits!(@slow $d, r!($p), Value::int($n as i32), $op, |$x, $y| $e)
                        }
                    }};
                    (@slow $d:ident, $a:expr, $b:expr, $op:expr, |$x:ident, $y:ident| $e:expr) => {{
                        let (x, y) = ($a, $b);
                        if x.is_num() && y.is_num() {
                            let ($x, $y) = (number::to_int32(x.as_num()), number::to_int32(y.as_num()));
                            r!($d) = Value::int($e);
                        } else {
                            let v = t!(self.arith($op, x, y));
                            r!($d) = v;
                        }
                    }};
                }
                macro_rules! ushr {
                    ($d:ident, $a:expr, $b:expr) => {{
                        let (x, y) = ($a, $b);
                        if x.is_num() && y.is_num() {
                            let n = (number::to_int32(x.as_num()) as u32).wrapping_shr(number::to_int32(y.as_num()) as u32);
                            r!($d) = if n <= i32::MAX as u32 { Value::int(n as i32) } else { Value::double(n as f64) };
                        } else {
                            let v = t!(self.arith(BinOp::UShr, x, y));
                            r!($d) = v;
                        }
                    }};
                }
                // A property by name: what most places find, a property of the object itself or
                // of one it inherits from, without a call.
                macro_rules! prop {
                    ($o:ident, $s:ident) => {{
                        let site = unsafe { sites.add($s as usize) };
                        let is_obj = kind!($o) == KIND_OBJ;
                        'found: {
                            if is_obj {
                                let st = unsafe { &*site };
                                let p = r!($o).as_obj();
                                if p.shape.0 == st.shape {
                                    if st.kind == 1 {
                                        let x = p.slot(st.slot as usize);
                                        if !x.is_empty() {
                                            break 'found x;
                                        }
                                    } else if st.kind == 2 && st.epoch == self.epoch {
                                        break 'found Gc(st.holder).slot(st.slot as usize);
                                    }
                                }
                            }
                            t!(self.get_site(r!($o), is_obj, site))
                        }
                    }};
                }
                // `++x` and `--x`, and `x++` and `x--`, each with its own code: one more or less.
                macro_rules! step {
                    ($d:ident, $x:ident, $by:expr) => {{
                        if kind!($x) == KIND_INT {
                            let n = r!($x).as_int();
                            r!($d) = match n.checked_add($by) {
                                Some(n) => Value::int(n),
                                None => Value::double(n as f64 + $by as f64),
                            };
                        } else {
                            let x = t!(self.to_numeric(r!($x)));
                            r!($d) = if x.is_big() { self.big(x.as_big().n.add(&crate::bigint::BigInt::from_i64($by as i64))) } else { Value::num(x.as_num() + $by as f64) };
                        }
                    }};
                }
                macro_rules! step_after {
                    ($d:ident, $x:ident, $by:expr) => {{
                        let v = r!($x);
                        if kind!($x) == KIND_INT {
                            r!($d) = v;
                            r!($x) = match v.as_int().checked_add($by) {
                                Some(n) => Value::int(n),
                                None => Value::double(v.as_int() as f64 + $by as f64),
                            };
                        } else {
                            let v = t!(self.to_numeric(v));
                            r!($d) = v;
                            r!($x) = if v.is_big() { self.big(v.as_big().n.add(&crate::bigint::BigInt::from_i64($by as i64))) } else { Value::num(v.as_num() + $by as f64) };
                        }
                    }};
                }
                macro_rules! less {
                    ($x:ident, reg $y:ident, $op:tt) => {{
                        if kind!($x) == KIND_INT && kind!($y) == KIND_INT {
                            r!($x).as_int() $op r!($y).as_int()
                        } else {
                            less!(@slow r!($x), r!($y), $op)
                        }
                    }};
                    ($x:ident, int $n:ident, $op:tt) => {{
                        if kind!($x) == KIND_INT {
                            r!($x).as_int() $op $n as i32
                        } else {
                            less!(@slow r!($x), Value::int($n as i32), $op)
                        }
                    }};
                    (@slow $x:expr, $y:expr, $op:tt) => {{
                        let (x, y) = ($x, $y);
                        if x.is_num() && y.is_num() {
                            x.as_num() $op y.as_num()
                        } else {
                            use std::cmp::Ordering::*;
                            let _ = (Less, Equal, Greater);
                            match t!(self.compare(x, y, true)) {
                                Some(o) => (o as i32) $op 0,
                                None => false,
                            }
                        }
                    }};
                }
                // `===` of two registers, or of a register and a small number in the instruction.
                macro_rules! same {
                    ($x:ident, reg $y:ident) => {{
                        let k = kind!($x);
                        if (k == KIND_INT && kind!($y) == KIND_INT) || k == KIND_OBJ { r!($x) == r!($y) } else { self.strict_eq(r!($x), r!($y)) }
                    }};
                    ($x:ident, int $n:ident) => {{
                        if kind!($x) == KIND_INT { r!($x).as_int() == $n as i32 } else { self.strict_eq(r!($x), Value::int($n as i32)) }
                    }};
                }
                // `==`: two small integers are compared here, and two objects.
                macro_rules! alike {
                    ($x:ident, $y:ident) => {{
                        let (k, l) = (kind!($x), kind!($y));
                        if k == KIND_INT && l == KIND_INT {
                            r!($x) == r!($y)
                        } else if k == KIND_OBJ && l == KIND_OBJ {
                            // As `loose_eq` has it: the same object, or two that say they are undefined.
                            let (x, y) = (r!($x), r!($y));
                            x == y || (x.as_obj().has(MASQUERADES) && y.as_obj().has(MASQUERADES))
                        } else {
                            let (x, y) = (r!($x), r!($y));
                            if y.is_nullish() {
                                x.is_nullish() || (x.is_obj() && x.as_obj().has(MASQUERADES))
                            } else {
                                t!(self.loose_eq(x, y))
                            }
                        }
                    }};
                }
                macro_rules! branch {
                    ($c:expr, $o:expr) => {
                        if $c {
                            jump!($o)
                        }
                    };
                }
                // Call a function written in JavaScript: its frame lies after this one, which
                // was the last, and the interpreter goes on in it.
                macro_rules! enter {
                    ($o:expr, $c:expr, $at:expr, $n:expr, $d:expr) => {{
                        unsafe { (*fp).ip = ip };
                        if let Some(quick) = unsafe { self.quick_frame($o, $c, $at, $n, $d) } {
                            unsafe {
                                fp = fp.add(1);
                                regs = $at.add(1);
                                body = quick;
                                ip = body.ops.as_ptr();
                                sites = (*body.sites.get()).as_mut_ptr();
                            }
                            warm!();
                            continue;
                        }
                        t!(self.push_frame($at, $n, UNDEFINED, $d, 0));
                        load!();
                        warm!();
                        continue;
                    }};
                }
                // Round a loop again if the test at its end holds.
                macro_rules! turn {
                    ($c:expr, $o:expr) => {
                        if $c {
                            jump!($o);
                            self.fuel -= 1;
                            if self.fuel == 0 {
                                t!(self.tick());
                            }
                            self.safepoint();
                            if !ONE {
                                warm!();
                            }
                        }
                    };
                }
                macro_rules! reload {
                    () => {{
                        load!();
                        // Is it the machine code of that function that waits?
                        native = self.native_waiting();
                        if native.is_some() {
                            break 'op UNDEFINED;
                        }
                        continue;
                    }};
                }
                macro_rules! ret {
                    ($v:expr) => {{
                        let v = $v;
                        // The usual case: back to the JavaScript function that called, whose frame is
                        // the one before. Frames that Rust code or `new` made, and those of async
                        // functions, have flags.
                        let flags = unsafe { (*fp).flags };
                        if flags & !NEW == 0 {
                            // `new` gives the object it made unless the function returns another.
                            let v = if flags != 0 && !v.is_obj() { r!(0) } else { v };
                            unsafe {
                                let to = (*fp).ret;
                                self.frames.set_len(self.frames.len() - 1);
                                if (*fp).args.is_some() {
                                    (*fp).args = None;
                                }
                                fp = fp.sub(1);
                                regs = (*fp).regs;
                                ip = (*fp).ip;
                                body = &*(*fp).body;
                                sites = (*body.sites.get()).as_mut_ptr();
                                self.realm = (*fp).realm;
                                self.top = regs.add(body.nregs as usize);
                                *regs.add(to as usize) = v;
                                if (*fp).native != self.jit.stub {
                                    native = Some(((*fp).native, v));
                                    break 'op UNDEFINED;
                                }
                            }
                            continue;
                        }
                        unsafe { (*fp).ip = ip };
                        if let Some(v) = self.leave(v) {
                            return Ok(v);
                        }
                        reload!()
                    }};
                }
                macro_rules! key {
                    ($c:expr) => {{
                        let v = body.consts[$c as usize];
                        t!(self.to_key(v))
                    }};
                }
                loop {
                    if ONE && std::mem::replace(&mut stepped, true) {
                        unsafe { (*fp).ip = ip };
                        return Ok(UNDEFINED);
                    }
                    // Looked at where it lies: each arm reads the operands it has, and what comes
                    // before the jump to the arm, which is a good part of the work, stays short.
                    let op = unsafe { &*ip };
                    ip = unsafe { ip.add(1) };
                    match *op {
                        Op::Move(d, s) => r!(d) = r!(s),
                        Op::Const(d, c) => r!(d) = *unsafe { body.consts.get_unchecked(c as usize) },
                        Op::Int(d, n) => r!(d) = Value::int(n),
                        Op::Undef(d) => r!(d) = UNDEFINED,
                        Op::UndefN(d, n) => {
                            for i in d..d + n {
                                r!(i) = UNDEFINED;
                            }
                        }
                        Op::Null(d) => r!(d) = NULL,
                        Op::True(d) => r!(d) = TRUE,
                        Op::False(d) => r!(d) = FALSE,
                        Op::Empty(d) => r!(d) = EMPTY,

                        Op::Add(d, x, y) => math!(d, x, reg y, +, checked_add, |vm: &mut Vm, x, y| vm.add_values(x, y)),
                        Op::AddI(d, x, n) => math!(d, x, int n, +, checked_add, |vm: &mut Vm, x, y| vm.add_values(x, y)),
                        Op::Sub(d, x, y) => math!(d, x, reg y, -, checked_sub, |vm: &mut Vm, x, y| vm.arith(BinOp::Sub, x, y)),
                        Op::SubI(d, x, n) => math!(d, x, int n, -, checked_sub, |vm: &mut Vm, x, y| vm.arith(BinOp::Sub, x, y)),
                        Op::Mul(d, x, y) => {
                            if kind!(x) == KIND_INT && kind!(y) == KIND_INT {
                                let (p, q) = (r!(x).as_int(), r!(y).as_int());
                                r!(d) = match p.checked_mul(q) {
                                    Some(n) if n != 0 || (p | q) >= 0 => Value::int(n),
                                    _ => Value::double(p as f64 * q as f64),
                                };
                            } else {
                                math!(@slow d, r!(x), r!(y), *, |vm: &mut Vm, x, y| vm.arith(BinOp::Mul, x, y))
                            }
                        }
                        Op::MulI(d, x, n) => {
                            if kind!(x) == KIND_INT {
                                let (p, q) = (r!(x).as_int(), n as i32);
                                r!(d) = match p.checked_mul(q) {
                                    Some(n) if n != 0 || (p | q) >= 0 => Value::int(n),
                                    _ => Value::double(p as f64 * q as f64),
                                };
                            } else {
                                math!(@slow d, r!(x), Value::int(n as i32), *, |vm: &mut Vm, x, y| vm.arith(BinOp::Mul, x, y))
                            }
                        }
                        Op::Div(d, x, y) => {
                            let (x, y) = (r!(x), r!(y));
                            r!(d) = if x.is_num() && y.is_num() { Value::num(x.as_num() / y.as_num()) } else { t!(self.arith(BinOp::Div, x, y)) };
                        }
                        Op::Mod(d, x, y) => {
                            let (x, y) = (r!(x), r!(y));
                            r!(d) = if x.is_int() && y.is_int() && x.as_int() >= 0 && y.as_int() > 0 {
                                Value::int(x.as_int() % y.as_int())
                            } else {
                                t!(self.arith(BinOp::Mod, x, y))
                            };
                        }
                        Op::Exp(d, x, y) => {
                            let v = t!(self.arith(BinOp::Exp, r!(x), r!(y)));
                            r!(d) = v;
                        }
                        Op::BitAnd(d, x, y) => bits!(d, x, reg y, BinOp::BitAnd, |a, b| a & b),
                        Op::AndI(d, x, n) => bits!(d, x, int n, BinOp::BitAnd, |a, b| a & b),
                        Op::BitOr(d, x, y) => bits!(d, x, reg y, BinOp::BitOr, |a, b| a | b),
                        Op::OrI(d, x, n) => bits!(d, x, int n, BinOp::BitOr, |a, b| a | b),
                        Op::BitXor(d, x, y) => bits!(d, x, reg y, BinOp::BitXor, |a, b| a ^ b),
                        Op::Shl(d, x, y) => bits!(d, x, reg y, BinOp::Shl, |a, b| a.wrapping_shl(b as u32)),
                        Op::ShlI(d, x, n) => bits!(d, x, int n, BinOp::Shl, |a, b| a.wrapping_shl(b as u32)),
                        Op::Shr(d, x, y) => bits!(d, x, reg y, BinOp::Shr, |a, b| a.wrapping_shr(b as u32)),
                        Op::ShrI(d, x, n) => bits!(d, x, int n, BinOp::Shr, |a, b| a.wrapping_shr(b as u32)),
                        Op::UShr(d, x, y) => ushr!(d, r!(x), r!(y)),
                        Op::UShrI(d, x, n) => ushr!(d, r!(x), Value::int(n as i32)),

                        Op::Lt(d, x, y) => r!(d) = Value::bool(less!(x, reg y, <)),
                        Op::Le(d, x, y) => r!(d) = Value::bool(less!(x, reg y, <=)),
                        Op::Gt(d, x, y) => r!(d) = Value::bool(less!(x, reg y, >)),
                        Op::Ge(d, x, y) => r!(d) = Value::bool(less!(x, reg y, >=)),
                        Op::SEq(d, x, y) => r!(d) = Value::bool(same!(x, reg y)),
                        Op::SNe(d, x, y) => r!(d) = Value::bool(!same!(x, reg y)),
                        Op::Eq(d, x, y) => {
                            let b = alike!(x, y);
                            r!(d) = Value::bool(b);
                        }
                        Op::Ne(d, x, y) => {
                            let b = alike!(x, y);
                            r!(d) = Value::bool(!b);
                        }
                        Op::In(d, x, y) => {
                            let Some(o) = r!(y).to_obj() else {
                                let s = self.show(r!(y));
                                t!(self.type_err(&format!("Cannot use 'in' operator to search for a key in {s}")))
                            };
                            let k = t!(self.to_key(r!(x)));
                            let b = t!(self.has(o, k));
                            r!(d) = Value::bool(b);
                        }
                        Op::InstanceOf(d, x, y) => {
                            let b = match self.instance_quick(r!(x), r!(y)) {
                                Some(b) => b,
                                None => t!(self.instance_of(r!(x), r!(y))),
                            };
                            r!(d) = Value::bool(b);
                        }

                        Op::Neg(d, x) => {
                            let x = t!(self.to_numeric(r!(x)));
                            r!(d) = if x.is_int() && x.as_int() != 0 && x.as_int() != i32::MIN {
                                Value::int(-x.as_int())
                            } else if x.is_big() {
                                self.big(x.as_big().n.neg())
                            } else {
                                Value::double(-x.as_num())
                            };
                        }
                        Op::Plus(d, x) => {
                            let x = r!(x);
                            r!(d) = if x.is_num() { x } else { Value::num(t!(self.to_num(x))) };
                        }
                        Op::Not(d, x) => r!(d) = Value::bool(!self.truthy(r!(x))),
                        Op::BitNot(d, x) => {
                            let x = t!(self.to_numeric(r!(x)));
                            r!(d) = if x.is_big() { self.big(x.as_big().n.not()) } else { Value::int(!number::to_int32(x.as_num())) };
                        }
                        Op::TypeOf(d, x) => {
                            let k = self.type_of(r!(x));
                            r!(d) = self.core.atoms.list[k.0 as usize];
                        }
                        Op::Inc(d, x) => step!(d, x, 1),
                        Op::Dec(d, x) => step!(d, x, -1),
                        Op::PostInc(d, x) => step_after!(d, x, 1),
                        Op::PostDec(d, x) => step_after!(d, x, -1),
                        Op::ToNumeric(d, x) => {
                            let x = r!(x);
                            r!(d) = if x.is_num() { x } else { t!(self.to_numeric(x)) };
                        }
                        Op::ToStr(d, x) => {
                            let s = t!(self.to_str(r!(x)));
                            r!(d) = Value::str(s);
                        }
                        Op::ToKey(d, x) => {
                            let x = r!(x);
                            if !x.is_str() && !x.is_sym() && !x.is_int() {
                                let k = t!(self.to_key(x));
                                r!(d) = self.key_value(k);
                            } else {
                                r!(d) = x;
                            }
                        }
                        Op::Concat(d, b, n) => {
                            let mut s = r!(b).as_str();
                            for i in 1..n {
                                s = t!(self.concat(s, r!(b + i).as_str())).as_str();
                            }
                            r!(d) = Value::str(s);
                        }

                        Op::Jmp(o) => jump!(o),
                        Op::Loop(o) => {
                            jump!(o);
                            self.fuel -= 1;
                            if self.fuel == 0 {
                                t!(self.tick());
                            }
                            self.safepoint();
                            if !ONE {
                                warm!();
                            }
                        }
                        Op::LLt(x, y, o) => turn!(less!(x, reg y, <), o),
                        Op::LLe(x, y, o) => turn!(less!(x, reg y, <=), o),
                        Op::LGt(x, y, o) => turn!(less!(x, reg y, >), o),
                        Op::LGe(x, y, o) => turn!(less!(x, reg y, >=), o),
                        Op::LNe(x, y, o) => turn!(!alike!(x, y), o),
                        Op::LSNe(x, y, o) => turn!(!same!(x, reg y), o),
                        Op::LLtI(x, n, o) => turn!(less!(x, int n, <), o),
                        Op::LLeI(x, n, o) => turn!(less!(x, int n, <=), o),
                        Op::LGtI(x, n, o) => turn!(less!(x, int n, >), o),
                        Op::LGeI(x, n, o) => turn!(less!(x, int n, >=), o),
                        Op::LT(x, o) => {
                            let x = r!(x);
                            turn!(if x.is_bool() { x == TRUE } else { self.truthy(x) }, o);
                        }
                        Op::LNeNull(x, o) => {
                            let x = r!(x);
                            turn!(!(x.is_nullish() || (x.is_obj() && x.as_obj().has(MASQUERADES))), o)
                        }
                        Op::JT(x, o) => {
                            let x = r!(x);
                            branch!(if x.is_bool() { x == TRUE } else { self.truthy(x) }, o);
                        }
                        Op::JF(x, o) => {
                            let x = r!(x);
                            branch!(if x.is_bool() { x == FALSE } else { !self.truthy(x) }, o);
                        }
                        Op::JNullish(x, o) => branch!(r!(x).is_nullish(), o),
                        Op::JNotNullish(x, o) => branch!(!r!(x).is_nullish(), o),
                        Op::JEqNull(x, o) => {
                            let x = r!(x);
                            branch!(x.is_nullish() || (x.is_obj() && x.as_obj().has(MASQUERADES)), o)
                        }
                        Op::JNeNull(x, o) => {
                            let x = r!(x);
                            branch!(!(x.is_nullish() || (x.is_obj() && x.as_obj().has(MASQUERADES))), o)
                        }
                        Op::JUndef(x, o) => branch!(r!(x).is_undef(), o),
                        Op::JNotUndef(x, o) => branch!(!r!(x).is_undef(), o),
                        Op::JLt(x, y, o) => branch!(less!(x, reg y, <), o),
                        Op::JLe(x, y, o) => branch!(less!(x, reg y, <=), o),
                        Op::JGt(x, y, o) => branch!(less!(x, reg y, >), o),
                        Op::JGe(x, y, o) => branch!(less!(x, reg y, >=), o),
                        Op::JNLt(x, y, o) => branch!(!less!(x, reg y, <), o),
                        Op::JNLe(x, y, o) => branch!(!less!(x, reg y, <=), o),
                        Op::JNGt(x, y, o) => branch!(!less!(x, reg y, >), o),
                        Op::JNGe(x, y, o) => branch!(!less!(x, reg y, >=), o),
                        Op::JLtI(x, n, o) => branch!(less!(x, int n, <), o),
                        Op::JLeI(x, n, o) => branch!(less!(x, int n, <=), o),
                        Op::JGtI(x, n, o) => branch!(less!(x, int n, >), o),
                        Op::JGeI(x, n, o) => branch!(less!(x, int n, >=), o),
                        Op::JNLtI(x, n, o) => branch!(!less!(x, int n, <), o),
                        Op::JNLeI(x, n, o) => branch!(!less!(x, int n, <=), o),
                        Op::JNGtI(x, n, o) => branch!(!less!(x, int n, >), o),
                        Op::JNGeI(x, n, o) => branch!(!less!(x, int n, >=), o),
                        Op::JSEq(x, y, o) => branch!(same!(x, reg y), o),
                        Op::JSNe(x, y, o) => branch!(!same!(x, reg y), o),
                        Op::JSEqI(x, n, o) => branch!(same!(x, int n), o),
                        Op::JSNeI(x, n, o) => branch!(!same!(x, int n), o),
                        Op::JEq(x, y, o) => branch!(alike!(x, y), o),
                        Op::JNe(x, y, o) => branch!(!alike!(x, y), o),

                        Op::NewEnv(d, p, n) => {
                            let parent = if p == u16::MAX { UNDEFINED } else { r!(p) };
                            let mut e = self.core.heap.env(parent, n as usize);
                            for i in 0..n as usize {
                                e.set(i, EMPTY);
                            }
                            r!(d) = Value::env(e);
                        }
                        Op::CopyEnv(d, s) => {
                            let s = r!(s).as_env();
                            let mut e = self.core.heap.env(s.parent, s.n as usize);
                            for i in 0..s.n as usize {
                                e.set(i, s.get(i));
                            }
                            r!(d) = Value::env(e);
                        }
                        Op::ClosureEnv(d) => r!(d) = unsafe { (*fp).env },
                        Op::GetEnv(d, e, i) | Op::GetEnvC(d, e, i) => r!(d) = r!(e).as_env().get(i as usize),
                        Op::SetEnv(e, i, s) => r!(e).as_env().set(i as usize, r!(s)),
                        Op::GetUp(d, h, i) | Op::GetUpC(d, h, i) => {
                            let mut e = unsafe { (*fp).env }.as_env();
                            for _ in 0..h {
                                e = e.parent.as_env();
                            }
                            r!(d) = e.get(i as usize);
                        }
                        Op::SetUp(h, i, s) => {
                            let mut e = unsafe { (*fp).env }.as_env();
                            for _ in 0..h {
                                e = e.parent.as_env();
                            }
                            e.set(i as usize, r!(s));
                        }
                        Op::Check(x, c) => {
                            if r!(x).is_empty() {
                                let n = body.consts[c as usize].as_str().to_string();
                                t!(self.ref_err(&format!("Cannot access '{n}' before initialization")))
                            }
                        }
                        Op::CheckThis(x) => {
                            if r!(x).is_empty() {
                                t!(self.no_this());
                            }
                        }
                        Op::GetGlobal(d, s) | Op::GetGlobalSoft(d, s) => {
                            let site = unsafe { sites.add(s as usize) };
                            let s = unsafe { &*site };
                            if s.epoch == self.epoch {
                                let v = match s.kind {
                                    1 if self.realm.global.shape.0 == s.shape => self.realm.global.slot(s.slot as usize),
                                    4 => self.realm.lex[s.slot as usize],
                                    _ => EMPTY,
                                };
                                if !v.is_empty() {
                                    r!(d) = v;
                                    continue;
                                }
                            }
                            let v = t!(self.global_slow(site, matches!(op, Op::GetGlobalSoft(..))));
                            r!(d) = v;
                        }
                        Op::SetGlobal(x, s) => {
                            let site = unsafe { sites.add(s as usize) };
                            let s = unsafe { &*site };
                            if s.epoch == self.epoch {
                                let mut realm = self.realm;
                                if s.kind == 1 && realm.global.shape.0 == s.shape {
                                    realm.global.set_slot(s.slot as usize, r!(x));
                                    continue;
                                }
                                if s.kind == 4 {
                                    realm.lex[s.slot as usize] = r!(x);
                                    continue;
                                }
                            }
                            t!(self.set_global(r!(x), site, (*(*fp).code).strict));
                        }
                        Op::InitLex(x, c) => {
                            let k = key!(c);
                            let mut realm = self.realm;
                            if let Some(&(i, _)) = realm.lex_map.get(&k) {
                                realm.lex[i as usize] = r!(x);
                            }
                        }
                        Op::GlobalThis(d) => r!(d) = self.realm.this,

                        Op::GetProp(d, o, s) => {
                            let v = prop!(o, s);
                            r!(d) = v;
                        }
                        Op::GetLen(d, o, s) => {
                            let o = r!(o);
                            r!(d) = if o.is_obj() && o.as_obj().class == Class::Array {
                                let n = o.as_obj().len;
                                if n <= i32::MAX as u32 { Value::int(n as i32) } else { Value::double(n as f64) }
                            } else if o.is_str() {
                                Value::int(o.as_str().len as i32)
                            } else {
                                let _ = s;
                                t!(self.get_v(o, a::LENGTH))
                            };
                        }
                        Op::GetMethod(d, o, s) => {
                            let v = prop!(o, s);
                            r!(d + 1) = r!(o);
                            r!(d) = v;
                        }
                        Op::SetProp(o, x, s) => {
                            let site = unsafe { sites.add(s as usize) };
                            let is_obj = kind!(o) == KIND_OBJ;
                            if is_obj {
                                let st = unsafe { &*site };
                                let mut p = r!(o).as_obj();
                                if p.shape.0 == st.shape && st.kind == 1 {
                                    p.set_slot(st.slot as usize, r!(x));
                                    continue;
                                }
                            }
                            t!(self.set_site(r!(o), is_obj, r!(x), site, (*(*fp).code).strict))
                        }
                        Op::GetElem(d, o, i) => {
                            let quick = kind!(o) == KIND_OBJ && kind!(i) == KIND_INT;
                            let (o, i) = (r!(o), r!(i));
                            if quick {
                                let p = o.as_obj();
                                if let Some(&v) = p.elems.get(i.as_int() as u32 as usize) {
                                    if !v.is_empty() && !p.has(EXOTIC) {
                                        r!(d) = v;
                                        continue;
                                    }
                                } else if p.class == Class::Typed {
                                    if let Some(v) = Vm::quick_get(p, i.as_int() as u32) {
                                        r!(d) = v;
                                        continue;
                                    }
                                }
                            }
                            let v = t!(self.get_elem(o, i));
                            r!(d) = v;
                        }
                        Op::GetElemMethod(d, o, i) => {
                            let o = r!(o);
                            let v = t!(self.get_elem(o, r!(i)));
                            r!(d) = v;
                            r!(d + 1) = o;
                        }
                        Op::SetElem(o, i, x) => {
                            let quick = kind!(o) == KIND_OBJ && kind!(i) == KIND_INT;
                            let (o, i) = (r!(o), r!(i));
                            if quick {
                                let mut p = o.as_obj();
                                if !p.has(EXOTIC | FROZEN) {
                                    if let Some(v) = p.elems.get_mut(i.as_int() as u32 as usize) {
                                        if !v.is_empty() {
                                            *v = r!(x);
                                            continue;
                                        }
                                    }
                                } else if p.class == Class::Typed && Vm::quick_set(p, i.as_int() as u32, r!(x)) {
                                    continue;
                                }
                            }
                            t!(self.set_elem(o, i, r!(x), (*(*fp).code).strict));
                        }
                        Op::DelElem(d, o, i) => {
                            if r!(o).is_nullish() {
                                t!(self.type_err("Cannot convert undefined or null to object"))
                            }
                            let k = t!(self.to_key(r!(i)));
                            let o = t!(self.to_object(r!(o)));
                            let ok = t!(self.delete(o, k));
                            if !ok && unsafe { (*(*fp).code).strict } {
                                let n = self.core.text_of(k);
                                t!(self.type_err(&format!("Cannot delete property '{n}' of object")))
                            }
                            r!(d) = Value::bool(ok);
                        }
                        Op::HasName(d, o, c) => {
                            let k = unsafe { (*sites.add(c as usize)).key };
                            let o = r!(o).as_obj();
                            let mut yes = t!(self.has(o, k));
                            if yes {
                                let u = t!(self.get(o, sym::UNSCOPABLES));
                                if let Some(u) = u.to_obj() {
                                    let b = t!(self.get(u, k));
                                    yes = !self.truthy(b);
                                }
                            }
                            r!(d) = Value::bool(yes);
                        }
                        Op::DelName(d, c) => {
                            let k = key!(c);
                            let ok = !self.realm.lex_map.contains_key(&k) && t!(self.delete(self.realm.global, k));
                            r!(d) = Value::bool(ok);
                        }
                        Op::PrivateName(d, x) => {
                            let s = self.core.symbol(r!(x), true);
                            r!(d) = Value::sym(s);
                        }
                        Op::GetPrivate(d, o, k) => {
                            let v = t!(self.get_private(r!(o), r!(k)));
                            r!(d) = v;
                        }
                        Op::SetPrivate(o, k, x) => t!(self.set_private(r!(o), r!(k), r!(x))),
                        Op::HasPrivate(d, o, k) => {
                            let Some(o) = r!(o).to_obj() else { t!(self.type_err("Cannot use 'in' operator to search for a private field in a value that is not an object")) };
                            r!(d) = Value::bool(o.shape.find(r!(k).as_sym().key).is_some());
                        }
                        Op::DefPrivate(o, k, x) => t!(self.def_private(r!(o), r!(k), r!(x), WRITABLE)),
                        Op::DefPrivateMethod(o, k, x) => t!(self.def_private(r!(o), r!(k), r!(x), 0)),
                        Op::DefPrivateGet(o, k, x) => t!(self.def_private_accessor(r!(o), r!(k), r!(x), false)),
                        Op::DefPrivateSet(o, k, x) => t!(self.def_private_accessor(r!(o), r!(k), r!(x), true)),
                        Op::GetSuper(d, b) => {
                            let home = r!(b).to_obj().and_then(|f| f.closure()).map_or(UNDEFINED, |c| c.home);
                            let Some(h) = home.to_obj() else { t!(self.syntax_err("'super' keyword unexpected here")) };
                            if r!(b + 2).is_empty() {
                                t!(self.no_this());
                            }
                            let p = t!(self.get_proto(h));
                            let k = t!(self.to_key(r!(b + 1)));
                            let v = match p {
                                Some(p) => t!(self.get_from(p, k, r!(b + 2))),
                                None => t!(self.get_v(NULL, k)),
                            };
                            r!(d) = v;
                        }
                        Op::SetSuper(b) => {
                            let home = r!(b).to_obj().and_then(|f| f.closure()).map_or(UNDEFINED, |c| c.home);
                            let Some(h) = home.to_obj() else { t!(self.syntax_err("'super' keyword unexpected here")) };
                            let p = t!(self.get_proto(h));
                            let k = t!(self.to_key(r!(b + 1)));
                            let ok = match p {
                                Some(p) => t!(self.set_from(p, k, r!(b + 3), r!(b + 2))),
                                None => t!(self.set_v(NULL, k, r!(b + 3))),
                            };
                            if !ok && unsafe { (*(*fp).code).strict } {
                                t!(self.cannot_set(UNDEFINED, k))
                            }
                        }

                        Op::Call(d, b, n) => {
                            let is_obj = kind!(b) == KIND_OBJ;
                            let f = r!(b);
                            if is_obj {
                                let o = f.as_obj();
                                if let Data::Func(c) = unsafe { &(*o.0).data } {
                                    let at = unsafe { regs.add(b as usize) };
                                    enter!(o, c, at, n as usize, d);
                                }
                                if o.has(CALLABLE) {
                                    if f == self.realm.fn_apply || f == self.realm.fn_call {
                                        let at = unsafe { regs.add(b as usize) };
                                        if let Some(n) = unsafe { self.forward(at, n as usize, f == self.realm.fn_apply) } {
                                            let o = unsafe { (*at).as_obj() };
                                            if let Data::Func(c) = unsafe { &(*o.0).data } {
                                                enter!(o, c, at, n, d);
                                            }
                                        }
                                    }
                                    let v = t!(self.call_native(regs.add(b as usize), n as usize, UNDEFINED));
                                    r!(d) = v;
                                    continue;
                                }
                            }
                            unsafe { (*fp).ip = ip };
                            break 'op self.not_a_function(b, f, "function");
                        }
                        Op::New(d, b, n) => {
                            // The function, a place for `this`, the arguments.
                            let f = r!(b);
                            if !f.is_ctor() {
                                unsafe { (*fp).ip = ip };
                                break 'op self.not_a_function(b, f, "constructor");
                            }
                            r!(b + 1) = EMPTY;
                            if let Data::Func(c) = unsafe { &(*f.as_obj().0).data } {
                                let at = unsafe { regs.add(b as usize) };
                                unsafe { (*fp).ip = ip };
                                if let Some(quick) = unsafe { self.quick_new(f.as_obj(), c, at, n as usize, d) } {
                                    unsafe {
                                        fp = fp.add(1);
                                        regs = at.add(1);
                                        body = quick;
                                        ip = body.ops.as_ptr();
                                        sites = (*body.sites.get()).as_mut_ptr();
                                    }
                                    warm!();
                                    continue;
                                }
                                if let Some(v) = t!(self.push_frame(at, n as usize, f, d, 0)) {
                                    r!(d) = v;
                                    continue;
                                }
                                load!();
                                warm!();
                                continue;
                            }
                            let v = t!(self.call_native(regs.add(b as usize), n as usize, f));
                            r!(d) = v;
                        }
                        Op::CallSpread(d, b) => {
                            let f = r!(b);
                            if !f.is_callable() {
                                unsafe { (*fp).ip = ip };
                                break 'op self.not_a_function(b, f, "function");
                            }
                            let args = r!(b + 2).as_obj();
                            let v = t!(self.call(f, r!(b + 1), &args.elems));
                            r!(d) = v;
                        }
                        Op::NewSpread(d, b) => {
                            let args = r!(b + 2).as_obj();
                            let v = t!(self.construct(r!(b), &args.elems, r!(b)));
                            r!(d) = v;
                        }
                        Op::Eval(d, b, n) => {
                            // The instruction after this one tells the scope.
                            let Op::Const(env, c) = (unsafe { *ip }) else { unreachable!() };
                            ip = unsafe { ip.add(1) };
                            let f = r!(b);
                            if f == self.realm.eval {
                                let x = if n > 0 { r!(b + 2) } else { UNDEFINED };
                                let env = if env == u16::MAX { unsafe { (*fp).env } } else { r!(env) };
                                let v = t!(self.direct_eval(x, body.consts[c as usize].as_int() as u32, env));
                                r!(d) = v;
                            } else {
                                if !f.is_callable() {
                                    unsafe { (*fp).ip = ip };
                                    break 'op self.not_a_function(b, f, "function");
                                }
                                let args = Args { at: unsafe { regs.add(b as usize + 2) }, n: n as usize };
                                let v = t!(self.call(f, r!(b + 1), args.all()));
                                r!(d) = v;
                            }
                        }
                        Op::SuperCall(d, b, n) => {
                            let p = Value::or_null(t!(self.get_proto(r!(b).as_obj())));
                            let args = Args { at: unsafe { regs.add(b as usize + 2) }, n: n as usize };
                            if !p.is_ctor() {
                                t!(self.type_err("Super constructor is not a constructor"))
                            }
                            let v = t!(self.construct(p, args.all(), r!(b + 1)));
                            r!(d) = v;
                        }
                        Op::SuperSpread(d, b) => {
                            let p = Value::or_null(t!(self.get_proto(r!(b).as_obj())));
                            if !p.is_ctor() {
                                t!(self.type_err("Super constructor is not a constructor"))
                            }
                            let args = r!(b + 2).as_obj();
                            let v = t!(self.construct(p, &args.elems, r!(b + 1)));
                            r!(d) = v;
                        }
                        Op::RunFields(o, f) => {
                            let fields = r!(f).as_obj().closure().map_or(UNDEFINED, |c| c.fields);
                            if !fields.is_undef() {
                                t!(self.call(fields, r!(o), &[]));
                            }
                        }
                        Op::Ret(x) => ret!(r!(x)),
                        Op::RetUndef => ret!(UNDEFINED),
                        Op::RetDerived(x, this) => {
                            let v = t!(self.cross_check(r!(x), r!(this)));
                            ret!(v)
                        }

                        Op::Closure(d, i, e) => {
                            let env = if e == u16::MAX { unsafe { (*fp).env } } else { r!(e) };
                            let f = self.closure(body.funcs[i as usize].clone(), env);
                            r!(d) = Value::obj(f);
                        }
                        Op::Object(d) => r!(d) = Value::obj(self.object()),
                        Op::Array(d, n) => {
                            let v = Vec::with_capacity(n.min(1 << 16) as usize);
                            r!(d) = Value::obj(self.array(v));
                        }
                        Op::Push(t, x) => {
                            let mut o = r!(t).as_obj();
                            o.elems.push(r!(x));
                            o.len += 1;
                        }
                        Op::PushHole(t) => {
                            let mut o = r!(t).as_obj();
                            o.elems.push(EMPTY);
                            o.len += 1;
                        }
                        Op::Spread(t, x) => {
                            let mut o = r!(t).as_obj();
                            t!(self.iterate(r!(x), |_, v| {
                                o.elems.push(v);
                                o.len += 1;
                                Ok(())
                            }));
                        }
                        Op::DefProp(o, x, s) => {
                            let site = unsafe { &mut *sites.add(s as usize) };
                            let mut p = r!(o).as_obj();
                            if site.kind == 3 && p.shape.0 == site.shape {
                                let i = site.slot as usize;
                                p.reserve(i);
                                p.shape = Gc(site.next);
                                p.set_slot(i, r!(x));
                                continue;
                            }
                            let k = site.key;
                            if !k.is_index() && !p.has(EXOTIC | IS_PROTO) && p.has(EXTENSIBLE) && !p.shape.own && p.shape.find(k).is_none() {
                                let before = p.shape;
                                self.add_slot(p, k, ALL, r!(x));
                                if !p.shape.own {
                                    *site = Site { kind: 3, slot: p.shape.count - 1, shape: before.0, next: p.shape.0, ..Site::new(k) };
                                }
                            } else {
                                t!(self.create_or_throw(p, k, r!(x)));
                            }
                        }
                        Op::DefElem(o, i, x) => {
                            let k = t!(self.to_key(r!(i)));
                            t!(self.create_or_throw(r!(o).as_obj(), k, r!(x)));
                        }
                        Op::DefMethod(o, i, x) => {
                            let k = t!(self.to_key(r!(i)));
                            t!(self.define_or_throw(r!(o).as_obj(), k, Desc::data(r!(x), HIDDEN)));
                        }
                        Op::DefGet(o, i, x) | Op::DefGetH(o, i, x) | Op::DefSet(o, i, x) | Op::DefSetH(o, i, x) => {
                            let k = t!(self.to_key(r!(i)));
                            let f = if matches!(op, Op::DefGet(..) | Op::DefSet(..)) { ENUMERABLE | CONFIGURABLE } else { CONFIGURABLE };
                            let mut desc = Desc::accessor(r!(x), r!(x), f);
                            desc.has &= if matches!(op, Op::DefGet(..) | Op::DefGetH(..)) { !crate::object::HAS_SET } else { !crate::object::HAS_GET };
                            if desc.has & crate::object::HAS_GET == 0 {
                                desc.get = UNDEFINED;
                            } else {
                                desc.set = UNDEFINED;
                            }
                            t!(self.define_or_throw(r!(o).as_obj(), k, desc));
                        }
                        Op::SetProto(o, x) => {
                            let x = r!(x);
                            if x.is_obj() || x.is_null() {
                                t!(self.set_proto(r!(o).as_obj(), x.to_obj()));
                            }
                        }
                        Op::CopyProps(o, x) => t!(self.copy_props(r!(o).as_obj(), r!(x), &[])),
                        Op::CopyRest(d, x, taken) => {
                            let mut keys = Vec::new();
                            for i in 0..r!(taken).as_obj().elems.len() {
                                let v = r!(taken).as_obj().elems[i];
                                keys.push(t!(self.to_key(v)));
                            }
                            let o = self.object();
                            t!(self.copy_props(o, r!(x), &keys));
                            r!(d) = Value::obj(o);
                        }
                        Op::SetHome(f, h) => {
                            if let Some(c) = r!(f).to_obj().and_then(|f| f.closure()) {
                                c.home = r!(h);
                            }
                        }
                        Op::SetName(f, k, prefix) => t!(self.set_fn_name(r!(f), r!(k), prefix)),
                        Op::Regex(d, c) => {
                            let v = t!(self.new_regexp(body.consts[c as usize].as_str(), body.consts[c as usize + 1].as_str()));
                            r!(d) = v;
                        }
                        Op::Template(d, i) => r!(d) = self.template(body, i),
                        Op::Class(b, parent, ctor) => t!(self.make_class(regs.add(b as usize), r!(parent), r!(ctor))),
                        Op::SetFields(c, f) => {
                            if let Some(k) = r!(c).as_obj().closure() {
                                k.fields = r!(f);
                            }
                        }
                        Op::MakeArgs(d, e) => {
                            let env = if e == u16::MAX { UNDEFINED } else { r!(e) };
                            r!(d) = self.make_arguments(env);
                        }
                        Op::MakeRest(d, n) => {
                            let args = unsafe { &*fp }.args.as_deref().unwrap_or(&[]);
                            let v = args.get(n as usize..).unwrap_or(&[]).to_vec();
                            r!(d) = Value::obj(self.array(v));
                        }
                        Op::Callee(d) => r!(d) = Value::obj(unsafe { (*fp).func }),
                        Op::NewTarget(d) => r!(d) = unsafe { (*fp).new_target },
                        Op::ToObj(d, x) => {
                            let o = t!(self.to_object(r!(x)));
                            r!(d) = Value::obj(o);
                        }
                        Op::NullProto(d) => r!(d) = Value::obj(self.object_of(Class::Object, None, Data::None)),

                        Op::Iter(it, x) => t!(self.start_iter(regs.add(it as usize), r!(x))),
                        Op::AsyncIter(it, x) => t!(self.start_async_iter(regs.add(it as usize), r!(x))),
                        Op::IterNext(d, it) => {
                            let v = t!(self.step_iter(regs.add(it as usize)));
                            r!(d) = v.unwrap_or(UNDEFINED);
                        }
                        Op::IterStep(it, d, o) => match t!(self.step_iter(regs.add(it as usize))) {
                            Some(v) => r!(d) = v,
                            None => jump!(o),
                        },
                        Op::IterClose(it) => t!(self.close_iter(regs.add(it as usize))),
                        Op::IterCloseQuiet(it, x) => {
                            let r = self.close_iter(unsafe { regs.add(it as usize) });
                            if r!(x) == FORCED {
                                t!(r);
                            }
                        }
                        Op::IterRest(d, it) => {
                            let mut o = self.array(Vec::new());
                            r!(d) = Value::obj(o);
                            while let Some(v) = t!(self.step_iter(regs.add(it as usize))) {
                                o.elems.push(v);
                                o.len += 1;
                            }
                        }
                        Op::IterCall(d, it) => {
                            let v = t!(self.call(r!(it + 1), r!(it), &[]));
                            r!(d) = v;
                        }
                        Op::IterResult(d, x, o) => match t!(self.iter_result(r!(x))) {
                            Some(v) => r!(d) = v,
                            None => jump!(o),
                        },
                        Op::AsyncClose(d, it) => {
                            let i = r!(it);
                            let v = match t!(self.method(i, a::RETURN)) {
                                Some(f) => t!(self.call(f, i, &[])),
                                None => UNDEFINED,
                            };
                            r!(d) = v;
                        }
                        Op::CheckObj(x) => {
                            if !r!(x).is_obj() {
                                t!(self.type_err("Iterator result is not an object"))
                            }
                        }
                        Op::ForIn(d, x) => {
                            let x = r!(x);
                            let (keys, o) = if x.is_nullish() {
                                (Vec::new(), self.realm.global)
                            } else {
                                let o = t!(self.to_object(x));
                                (t!(self.for_in_keys(o)), o)
                            };
                            r!(d) = Value::obj(self.object_of(Class::ForIn, None, Data::ForIn(Box::new((keys, 0, o)))));
                        }
                        Op::ForInNext(it, d, o) => {
                            let s = r!(it).as_obj().for_in().unwrap();
                            let mut found = None;
                            while let Some(&k) = s.0.get(s.1) {
                                s.1 += 1;
                                // It may have been deleted since.
                                let there = (!s.2.has(EXOTIC) && self.plain_own(s.2, k).is_some()) || t!(self.has(s.2, k));
                                if there {
                                    found = Some(k);
                                    break;
                                }
                            }
                            match found {
                                Some(k) => r!(d) = self.key_value(k),
                                None => jump!(o),
                            }
                        }

                        Op::Throw(x) => {
                            unsafe { (*fp).ip = ip };
                            break 'op r!(x);
                        }
                        Op::ThrowConst(c) => {
                            let m = body.consts[c as usize].as_str().to_string();
                            match m.strip_prefix(['!', '&']) {
                                Some(m) => t!(self.ref_err(m)),
                                None => t!(self.type_err(&m)),
                            }
                        }
                        Op::ThrowNullish(x) => {
                            if r!(x).is_nullish() {
                                let s = self.describe(r!(x));
                                t!(self.type_err(&format!("Cannot destructure '{s}' as it is {s}.")))
                            }
                        }

                        Op::GenStart => {
                            unsafe { (*fp).ip = ip };
                            let (func, is_async) = unsafe { ((*fp).func, (*(*fp).code).is_async) };
                            let proto = t!(self.get(func, a::PROTOTYPE));
                            let (usual, class) = if is_async { (P::AsyncGenerator, Class::AsyncGenerator) } else { (P::Generator, Class::Generator) };
                            let proto = proto.to_obj().unwrap_or(unsafe { (*fp).realm }.proto(usual));
                            let s = self.put_away(State::Start);
                            let g = self.object_of(class, Some(proto), Data::Gen(Box::new(s)));
                            let f = self.pop_frame();
                            if f.flags & ENTRY != 0 {
                                self.signal = Signal::Return;
                                return Ok(Value::obj(g));
                            }
                            unsafe { *(*self.top_frame()).regs.add(f.ret as usize) = Value::obj(g) };
                            reload!();
                        }
                        Op::Yield(_, x) => {
                            let v = r!(x);
                            unsafe { (*fp).ip = ip };
                            self.suspend(State::Yielded);
                            self.signal = Signal::Yield;
                            return Ok(v);
                        }
                        Op::StarYield(b) => {
                            unsafe { (*fp).ip = ip };
                            let is_async = unsafe { (*(*fp).code).is_async };
                            let mut v = r!(b + 5);
                            if is_async {
                                v = t!(self.get(v.as_obj(), a::VALUE));
                            }
                            self.suspend(State::Yielded);
                            self.signal = Signal::Yield;
                            return Ok(v);
                        }
                        Op::Await(_, x) => {
                            let v = r!(x);
                            unsafe { (*fp).ip = ip };
                            if unsafe { (*fp).coro.is_some() } {
                                self.suspend(State::Awaiting);
                                self.signal = Signal::Await;
                                return Ok(v);
                            }
                            let p = self.first_wait(v);
                            let f = self.pop_frame();
                            if f.flags & ENTRY != 0 {
                                self.signal = Signal::Return;
                                return Ok(p);
                            }
                            unsafe { *(*self.top_frame()).regs.add(f.ret as usize) = p };
                            reload!();
                        }
                        Op::StarCall(b, o) => branch!(!t!(self.star_call(regs.add(b as usize))), o),
                        Op::StarResult(b, o) => {
                            let Some(p) = r!(b + 5).to_obj() else { t!(self.type_err("Iterator result is not an object")) };
                            let done = t!(self.get(p, a::DONE));
                            if self.truthy(done) {
                                let v = t!(self.get(p, a::VALUE));
                                r!(b + 5) = v;
                                r!(b + 6) = Value::bool(r!(b + 4) == Value::int(RETURN as i32));
                                jump!(o);
                            }
                        }
                        Op::Import(d, x, opts) => {
                            let from = unsafe { &*(*fp).code }.program.source.name.clone();
                            let v = t!(self.dynamic_import(r!(x), r!(opts), &from));
                            r!(d) = v;
                        }
                        Op::ImportMeta(d) => {
                            let v = t!(self.import_meta(&(&*(*fp).code).program));
                            r!(d) = v;
                        }
                        Op::GetImport(d, i) => {
                            let v = t!(self.import_value(&(&*(*fp).code).program, i as usize));
                            r!(d) = v;
                        }
                        Op::Nop => {}
                    }
                }
            };
            if ONE {
                return Err(err);
            }
            let left = match native.take() {
                Some((at, v)) => {
                    // The interpreter may have this frame again after that, or another.
                    match self.go_native(at, v) {
                        Back::On => None,
                        Back::Throw(e) => {
                            pending = Some(e);
                            None
                        }
                        Back::Return(v) => self.leave(v),
                        Back::Result(v) => {
                            // The frame that returned lies behind the last one, as it was.
                            unsafe {
                                let f = &*self.top_frame();
                                let to = (*self.top_frame().add(1)).ret;
                                *f.regs.add(to as usize) = v;
                                self.realm = f.realm;
                                self.top = f.regs.add((*f.body).nregs as usize);
                            }
                            None
                        }
                    }
                }
                None => self.unwind(err)?,
            };
            if left.is_some() {
                return Ok(left.unwrap_or(UNDEFINED));
            }
            load!();
            if pending.is_none() {
                native = self.native_waiting();
                if native.is_none() && body.native.get().is_some() {
                    native = self.native_at(body, ip).map(|at| (at, UNDEFINED));
                }
            }
        }
    }

    // What the objects of generators do.

    /// `next`, `throw` and `return` of a generator.
    pub fn generator_step(&mut self, this: Value, mode: u8, v: Value) -> Res {
        let s = this.to_obj().filter(|o| o.class == Class::Generator).and_then(|o| o.gener());
        let Some(s) = s else { return self.type_err("next method called on incompatible receiver") };
        if s.state == State::Start && mode != NEXT {
            s.state = State::Done;
        }
        match s.state {
            State::Running => return self.type_err("Generator is already running"),
            State::Done => {
                return match mode {
                    NEXT => Ok(self.result_object(UNDEFINED, true)),
                    THROW => Err(v),
                    _ => Ok(self.result_object(v, true)),
                };
            }
            _ => {}
        }
        let g = this.as_obj();
        let r = self.resume(g, mode, v);
        let s = g.gener().unwrap();
        match r {
            Ok(v) if self.signal == Signal::Yield => {
                // `yield*` passes the result object of the inner iterator on as it is.
                if matches!(unsafe { *s.ip.sub(1) }, Op::StarYield(_)) { Ok(v) } else { Ok(self.result_object(v, false)) }
            }
            Ok(v) => {
                s.state = State::Done;
                s.regs = Vec::new();
                Ok(self.result_object(v, true))
            }
            Err(e) => {
                s.state = State::Done;
                s.regs = Vec::new();
                Err(e)
            }
        }
    }

    /// A promise that something waited for is settled: go on.
    pub fn continue_async(&mut self, g: Gc<Obj>, ok: bool, v: Value) {
        if g.class == Class::AsyncGenerator {
            return self.async_gen_continue(g, ok, v);
        }
        let r = self.resume(g, if ok { NEXT } else { THROW }, v);
        let s = g.gener().unwrap();
        match r {
            Ok(v) if self.signal == Signal::Await => self.await_value(g, v),
            Ok(v) => {
                s.state = State::Done;
                self.resolve_promise(s.promise.as_obj(), v);
            }
            Err(e) => {
                s.state = State::Done;
                self.reject_promise(s.promise.as_obj(), e);
            }
        }
    }

    /// Ask something of an async generator.
    pub fn async_gen_ask(&mut self, this: Value, mode: u8, v: Value) -> Res {
        let p = self.new_promise();
        let Some(g) = this.to_obj().filter(|o| o.class == Class::AsyncGenerator) else {
            let e = self.error(P::TypeError, "next method called on incompatible receiver");
            self.reject_promise(p, e);
            return Ok(Value::obj(p));
        };
        let s = g.gener().unwrap();
        s.queue.push_back((mode, v, Value::obj(p)));
        if !matches!(s.state, State::Running | State::Awaiting) && s.closing == 0 {
            self.async_gen_drain(g);
        }
        Ok(Value::obj(p))
    }
    fn async_gen_drain(&mut self, g: Gc<Obj>) {
        loop {
            let s = g.gener().unwrap();
            let Some(&(mode, v, p)) = s.queue.front() else { return };
            if s.state == State::Start && mode != NEXT {
                s.state = State::Done;
            }
            if s.state == State::Done {
                match mode {
                    NEXT => {
                        s.queue.pop_front();
                        let r = self.result_object(UNDEFINED, true);
                        self.resolve_promise(p.as_obj(), r);
                    }
                    THROW => {
                        s.queue.pop_front();
                        self.reject_promise(p.as_obj(), v);
                    }
                    _ => {
                        s.closing = 1;
                        self.await_value(g, v);
                        return;
                    }
                }
                continue;
            }
            if mode == RETURN && matches!(unsafe { *s.ip.sub(1) }, Op::Yield(..)) {
                // The value to return is waited for at the `yield`.
                s.closing = 2;
                self.await_value(g, v);
                return;
            }
            let r = self.resume(g, mode, v);
            if !self.async_gen_outcome(g, r) {
                return;
            }
        }
    }
    /// See to why an async generator stopped. Can it go on with the next thing asked?
    fn async_gen_outcome(&mut self, g: Gc<Obj>, r: Res) -> bool {
        let s = g.gener().unwrap();
        match r {
            Ok(v) if self.signal == Signal::Await => {
                self.await_value(g, v);
                return false;
            }
            Ok(v) if self.signal == Signal::Yield => {
                let (_, _, p) = s.queue.pop_front().unwrap();
                let r = self.result_object(v, false);
                self.resolve_promise(p.as_obj(), r);
            }
            Ok(v) => {
                s.state = State::Done;
                let (_, _, p) = s.queue.pop_front().unwrap();
                let r = self.result_object(v, true);
                self.resolve_promise(p.as_obj(), r);
            }
            Err(e) => {
                s.state = State::Done;
                let (_, _, p) = s.queue.pop_front().unwrap();
                self.reject_promise(p.as_obj(), e);
            }
        }
        true
    }
    fn async_gen_continue(&mut self, g: Gc<Obj>, ok: bool, v: Value) {
        let s = g.gener().unwrap();
        let go = match std::mem::take(&mut s.closing) {
            1 => {
                let (_, _, p) = s.queue.pop_front().unwrap();
                if ok {
                    let r = self.result_object(v, true);
                    self.resolve_promise(p.as_obj(), r);
                } else {
                    self.reject_promise(p.as_obj(), v);
                }
                true
            }
            2 => {
                let r = self.resume(g, if ok { RETURN } else { THROW }, v);
                self.async_gen_outcome(g, r)
            }
            _ => {
                let r = self.resume(g, if ok { NEXT } else { THROW }, v);
                self.async_gen_outcome(g, r)
            }
        };
        if go {
            self.async_gen_drain(g);
        }
    }

    pub fn new_promise(&mut self) -> Gc<Obj> {
        let p = self.realm.proto(P::Promise);
        self.object_of(Class::Promise, Some(p), Data::Promise(Box::new(PromiseData::new())))
    }
}
