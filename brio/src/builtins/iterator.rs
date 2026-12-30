//! Iterators: those of arrays, strings, maps and sets, the helpers of `Iterator`, and generators.

use crate::atoms::*;
use crate::heap::Heap;
use crate::interp::{NEXT, RETURN, THROW};
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;

/// What an iterator goes over.
pub enum IterData {
    /// An object, where it is, and what is wanted: 0 keys, 1 values, 2 both.
    Array(Value, f64, u8),
    Str(Gc<Str>, usize),
    /// A map or a set.
    Table(Value, usize, u8),
    /// Matches of a regular expression: it, the string, whether to go on after the first, unicode.
    Matches(Value, Value, bool, bool),
    /// An iterator and its `next`.
    Wrap(Value, Value),
    /// A helper: which, the iterator, its `next`, the function, a count, the inner iterator, running.
    Helper(Help, Value, Value, Value, f64, Option<(Value, Value)>, bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Help {
    Map,
    Filter,
    Take,
    Drop,
    FlatMap,
    Done,
}

impl IterData {
    pub fn trace(&self, h: &mut Heap) {
        match self {
            IterData::Array(v, ..) | IterData::Table(v, ..) => h.mark(*v),
            IterData::Str(s, _) => h.mark(Value::str(*s)),
            IterData::Matches(a, b, ..) | IterData::Wrap(a, b) => {
                h.mark(*a);
                h.mark(*b);
            }
            IterData::Helper(_, a, b, c, _, d, _) => {
                for v in [a, b, c] {
                    h.mark(*v);
                }
                if let Some((x, y)) = d {
                    h.mark(*x);
                    h.mark(*y);
                }
            }
        }
    }
}

impl Vm {
    pub fn iter_object(&mut self, p: P, d: IterData) -> Value {
        let proto = self.realm.proto(p);
        Value::obj(self.object_of(Class::Iterator, Some(proto), Data::Iter(Box::new(d))))
    }
    /// The iterator that something is, and its `next`.
    fn direct(&mut self, v: Value) -> Res<(Value, Value)> {
        let Some(o) = v.to_obj() else {
            let s = self.show(v);
            return self.type_err(&format!("{s} is not an object"));
        };
        Ok((v, self.get(o, a::NEXT)?))
    }
    fn step(&mut self, it: (Value, Value)) -> Res<Option<Value>> {
        let r = self.call(it.1, it.0, &[])?;
        self.iter_result(r)
    }
    /// Run a function; if it throws, close the iterator and pass the error on.
    fn or_close<T>(&mut self, it: Value, r: Res<T>) -> Res<T> {
        if r.is_err() {
            let _ = self.close_iterator(it);
        }
        r
    }
    /// The iterator of something iterable; strings count only if asked.
    fn flattenable(&mut self, v: Value, strings: bool) -> Res<(Value, Value)> {
        if !v.is_obj() && !(strings && v.is_str()) {
            let s = self.show(v);
            return self.type_err(&format!("{s} is not an object"));
        }
        let i = match self.method(v, sym::ITERATOR)? {
            Some(f) => self.call(f, v, &[])?,
            None => v,
        };
        self.direct(i)
    }

    /// For `for await`: the async iterator, or one made of the other kind.
    pub fn start_async_iter(&mut self, it: *mut Value, v: Value) -> Res<()> {
        let i = match self.method(v, sym::ASYNC_ITERATOR)? {
            Some(f) => self.call(f, v, &[])?,
            None => {
                let Some(f) = self.method(v, sym::ITERATOR)? else {
                    let s = self.show(v);
                    return self.type_err(&format!("{s} is not async iterable"));
                };
                let i = self.call(f, v, &[])?;
                let w = self.direct(i)?;
                self.iter_object(P::AsyncFromSync, IterData::Wrap(w.0, w.1))
            }
        };
        let (i, next) = self.direct(i)?;
        unsafe {
            *it = i;
            *it.add(1) = next;
            *it.add(2) = FALSE;
        }
        Ok(())
    }
}

fn helper(vm: &mut Vm, this: Value, kind: Help, f: Value, n: f64) -> Res {
    let (i, next) = vm.direct(this)?;
    Ok(vm.iter_object(P::IteratorHelper, IterData::Helper(kind, i, next, f, n, None, false)))
}
fn need_iter(vm: &mut Vm, this: Value) -> Res<()> {
    if !this.is_obj() {
        let s = vm.show(this);
        return vm.type_err(&format!("{s} is not an object"));
    }
    Ok(())
}
fn need_fn(vm: &mut Vm, this: Value, f: Value) -> Res<()> {
    need_iter(vm, this)?;
    if !f.is_callable() {
        let r = vm.not_callable(f).map(|_| ());
        return vm.or_close(this, r);
    }
    Ok(())
}
fn limit(vm: &mut Vm, this: Value, v: Value) -> Res<f64> {
    need_iter(vm, this)?;
    let r = vm.to_num(v);
    let n = vm.or_close(this, r)?;
    let n = if n.is_nan() { -1.0 } else { n.trunc() };
    if n < 0.0 {
        let r = vm.range_err("The limit must be a positive number");
        return vm.or_close(this, r);
    }
    Ok(n)
}

fn helper_next(vm: &mut Vm, o: Gc<Obj>) -> Res<Option<Value>> {
    let Some(IterData::Helper(kind, i, next, f, n, inner, _)) = o.iter() else { return Ok(None) };
    let it = (*i, *next);
    match *kind {
        Help::Done => Ok(None),
        Help::Map => {
            let Some(v) = vm.step(it)? else { return Ok(None) };
            let r = vm.call(*f, UNDEFINED, &[v, Value::num(*n)]);
            *n += 1.0;
            vm.or_close(it.0, r).map(Some)
        }
        Help::Filter => loop {
            let Some(v) = vm.step(it)? else { return Ok(None) };
            let r = vm.call(*f, UNDEFINED, &[v, Value::num(*n)]);
            *n += 1.0;
            let r = vm.or_close(it.0, r)?;
            if vm.truthy(r) {
                return Ok(Some(v));
            }
        },
        Help::Take => {
            if *n <= 0.0 {
                vm.close_iterator(it.0)?;
                return Ok(None);
            }
            *n -= 1.0;
            vm.step(it)
        }
        Help::Drop => {
            while *n > 0.0 {
                *n -= 1.0;
                if vm.step(it)?.is_none() {
                    return Ok(None);
                }
            }
            vm.step(it)
        }
        Help::FlatMap => loop {
            if let Some(x) = *inner {
                let r = vm.step(x);
                if let Some(v) = vm.or_close(it.0, r)? {
                    return Ok(Some(v));
                }
                *inner = None;
            }
            let Some(v) = vm.step(it)? else { return Ok(None) };
            let r = vm.call(*f, UNDEFINED, &[v, Value::num(*n)]);
            *n += 1.0;
            let r = vm.or_close(it.0, r)?;
            let r = vm.flattenable(r, false);
            *inner = Some(vm.or_close(it.0, r)?);
        },
    }
}

/// Go over an iterator with a function that may stop it by giving a value.
fn over(vm: &mut Vm, this: Value, mut f: impl FnMut(&mut Vm, Value, f64) -> Res<Option<Value>>) -> Res<Option<Value>> {
    let it = vm.direct(this)?;
    let mut n = 0.0;
    while let Some(v) = vm.step(it)? {
        let r = f(vm, v, n);
        if let Some(x) = vm.or_close(it.0, r)? {
            vm.close_iterator(it.0)?;
            return Ok(Some(x));
        }
        n += 1.0;
    }
    Ok(None)
}

pub fn setup(vm: &mut Vm) {
    let mut r = vm.realm;
    let p = vm.proto_object(P::Iterator, P::Object);
    vm.symbol_method(p, sym::ITERATOR, "[Symbol.iterator]", 0, |_, this, _| Ok(this), HIDDEN);
    let c = vm.constructor(P::Iterator, "Iterator", 0, |vm, _, _| {
        if vm.new_target.is_undef() || vm.new_target == vm.callee {
            return vm.type_err("Abstract class Iterator not directly constructable");
        }
        vm.object_for(vm.new_target, P::Iterator, Class::Object, Data::None).map(Value::obj)
    });
    vm.method_on(c, "from", 1, |vm, _, args| {
        let (i, next) = vm.flattenable(args.get(0), true)?;
        let base = vm.realm.proto(P::Iterator);
        let mut o = i.as_obj();
        while let Some(q) = vm.get_proto(o)? {
            if q == base {
                return Ok(i);
            }
            o = q;
        }
        Ok(vm.iter_object(P::WrapIterator, IterData::Wrap(i, next)))
    });
    // These two are accessors, so that setting them on an object that inherits works.
    for (k, name) in [(sym::TO_STRING_TAG, "[Symbol.toStringTag]"), (a::CONSTRUCTOR, "constructor")] {
        let v = if k == a::CONSTRUCTOR { Value::obj(c) } else { vm.str("Iterator") };
        let kv = vm.text_value(k);
        let g = vm.native_data(&format!("get {name}"), 0, |vm, _, _| Ok(vm.data(0)), &[v]);
        let s = vm.native_data(
            &format!("set {name}"),
            1,
            |vm, this, args| {
                let Some(o) = this.to_obj() else { return vm.type_err("Iterator property set on a value that is not an object") };
                if o == vm.realm.proto(P::Iterator) {
                    return vm.type_err("Cannot assign to this property of Iterator.prototype");
                }
                let k = vm.to_key(vm.data(0))?;
                if vm.has_own(o, k)? { vm.set_or_throw(o, k, args.get(0))? } else { vm.create_or_throw(o, k, args.get(0))? }
                Ok(UNDEFINED)
            },
            &[kv],
        );
        if k == a::CONSTRUCTOR {
            let _ = vm.delete(p, k);
        }
        vm.put_accessor(p, k, Some(g), Some(s), CONFIGURABLE);
    }
    vm.methods_on(
        p,
        &[
            ("map", 1, |vm, this, args| {
                need_fn(vm, this, args.get(0))?;
                helper(vm, this, Help::Map, args.get(0), 0.0)
            }),
            ("filter", 1, |vm, this, args| {
                need_fn(vm, this, args.get(0))?;
                helper(vm, this, Help::Filter, args.get(0), 0.0)
            }),
            ("take", 1, |vm, this, args| {
                let n = limit(vm, this, args.get(0))?;
                helper(vm, this, Help::Take, UNDEFINED, n)
            }),
            ("drop", 1, |vm, this, args| {
                let n = limit(vm, this, args.get(0))?;
                helper(vm, this, Help::Drop, UNDEFINED, n)
            }),
            ("flatMap", 1, |vm, this, args| {
                need_fn(vm, this, args.get(0))?;
                helper(vm, this, Help::FlatMap, args.get(0), 0.0)
            }),
            ("reduce", 1, |vm, this, args| {
                need_fn(vm, this, args.get(0))?;
                let mut acc = if args.n > 1 { Some(args.get(1)) } else { None };
                over(vm, this, |vm, v, n| {
                    acc = Some(match acc {
                        Some(x) => vm.call(args.get(0), UNDEFINED, &[x, v, Value::num(n)])?,
                        None => v,
                    });
                    Ok(None)
                })?;
                match acc {
                    Some(v) => Ok(v),
                    None => vm.type_err("Reduce of a done iterator with no initial value"),
                }
            }),
            ("toArray", 0, |vm, this, _| {
                need_iter(vm, this)?;
                let mut out = vm.array(Vec::new());
                over(vm, this, |_, v, _| {
                    out.elems.push(v);
                    out.len += 1;
                    Ok(None)
                })?;
                Ok(Value::obj(out))
            }),
            ("forEach", 1, |vm, this, args| {
                need_fn(vm, this, args.get(0))?;
                over(vm, this, |vm, v, n| vm.call(args.get(0), UNDEFINED, &[v, Value::num(n)]).map(|_| None))?;
                Ok(UNDEFINED)
            }),
            ("some", 1, |vm, this, args| {
                need_fn(vm, this, args.get(0))?;
                let r = over(vm, this, |vm, v, n| {
                    let r = vm.call(args.get(0), UNDEFINED, &[v, Value::num(n)])?;
                    Ok(vm.truthy(r).then_some(TRUE))
                })?;
                Ok(r.unwrap_or(FALSE))
            }),
            ("every", 1, |vm, this, args| {
                need_fn(vm, this, args.get(0))?;
                let r = over(vm, this, |vm, v, n| {
                    let r = vm.call(args.get(0), UNDEFINED, &[v, Value::num(n)])?;
                    Ok((!vm.truthy(r)).then_some(FALSE))
                })?;
                Ok(r.unwrap_or(TRUE))
            }),
            ("find", 1, |vm, this, args| {
                need_fn(vm, this, args.get(0))?;
                let r = over(vm, this, |vm, v, n| {
                    let r = vm.call(args.get(0), UNDEFINED, &[v, Value::num(n)])?;
                    Ok(vm.truthy(r).then_some(v))
                })?;
                Ok(r.unwrap_or(UNDEFINED))
            }),
        ],
    );

    let hp = vm.proto_object(P::IteratorHelper, P::Iterator);
    vm.methods_on(
        hp,
        &[
            ("next", 0, |vm, this, _| {
                let Some((o, IterData::Helper(_, _, _, _, _, _, running))) = this.to_obj().and_then(|o| Some((o, o.iter()?))) else { return vm.incompatible("Iterator Helper.prototype.next", this) };
                if std::mem::replace(running, true) {
                    return vm.type_err("Generator is already running");
                }
                let r = helper_next(vm, o);
                *running = false;
                if !matches!(r, Ok(Some(_))) {
                    if let Some(IterData::Helper(k, ..)) = o.iter() {
                        *k = Help::Done;
                    }
                }
                let v = r?;
                Ok(vm.result_object(v.unwrap_or(UNDEFINED), v.is_none()))
            }),
            ("return", 0, |vm, this, _| {
                let Some(IterData::Helper(k, i, _, _, _, inner, running)) = this.to_obj().and_then(|o| o.iter()) else { return vm.incompatible("Iterator Helper.prototype.return", this) };
                if *running {
                    return vm.type_err("Generator is already running");
                }
                if *k != Help::Done {
                    *k = Help::Done;
                    if let Some(x) = inner.take() {
                        let r = vm.close_iterator(x.0);
                        vm.or_close(*i, r)?;
                    }
                    vm.close_iterator(*i)?;
                }
                Ok(vm.result_object(UNDEFINED, true))
            }),
        ],
    );
    vm.tag(hp, "Iterator Helper");
    let wp = vm.proto_object(P::WrapIterator, P::Iterator);
    vm.methods_on(
        wp,
        &[
            ("next", 0, |vm, this, _| match this.to_obj().and_then(|o| o.iter()) {
                Some(IterData::Wrap(i, n)) => vm.call(*n, *i, &[]),
                _ => vm.incompatible("next", this),
            }),
            ("return", 0, |vm, this, _| match this.to_obj().and_then(|o| o.iter()) {
                Some(IterData::Wrap(i, _)) => match vm.method(*i, a::RETURN)? {
                    Some(f) => vm.call(f, *i, &[]),
                    None => Ok(vm.result_object(UNDEFINED, true)),
                },
                _ => vm.incompatible("return", this),
            }),
        ],
    );

    let ap = vm.proto_object(P::ArrayIterator, P::Iterator);
    r.array_next = vm.method_on(ap, "next", 0, |vm, this, _| {
        let Some(IterData::Array(src, at, kind)) = this.to_obj().and_then(|o| o.iter()) else { return vm.incompatible("Array Iterator.prototype.next", this) };
        let Some(o) = src.to_obj() else { return Ok(vm.result_object(UNDEFINED, true)) };
        let n = if o.class == Class::Typed {
            match vm.typed_len(o) {
                Some(n) => n as f64,
                None => return vm.type_err("Cannot perform %ArrayIteratorPrototype%.next on a detached ArrayBuffer"),
            }
        } else {
            vm.length_of(o)?
        };
        if *at >= n {
            *src = UNDEFINED;
            return Ok(vm.result_object(UNDEFINED, true));
        }
        let i = *at;
        *at += 1.0;
        let k = Value::num(i);
        if *kind == 0 {
            return Ok(vm.result_object(k, false));
        }
        let key = vm.key_num(i);
        let v = vm.get(o, key)?;
        let v = if *kind == 1 { v } else { Value::obj(vm.array(vec![k, v])) };
        Ok(vm.result_object(v, false))
    });
    vm.tag(ap, "Array Iterator");
    let sp = vm.proto_object(P::StringIterator, P::Iterator);
    vm.method_on(sp, "next", 0, |vm, this, _| {
        let Some(IterData::Str(s, at)) = this.to_obj().and_then(|o| o.iter()) else { return vm.incompatible("String Iterator.prototype.next", this) };
        let c = s.chars();
        if *at >= c.len() {
            return Ok(vm.result_object(UNDEFINED, true));
        }
        let from = *at;
        *at += 1;
        if c.at(from) & 0xfc00 == 0xd800 && *at < c.len() && c.at(*at) & 0xfc00 == 0xdc00 {
            *at += 1;
        }
        let v = vm.slice(*s, from, *at);
        Ok(vm.result_object(v, false))
    });
    vm.tag(sp, "String Iterator");

    // Async iteration.
    let aip = vm.proto_object(P::AsyncIterator, P::Object);
    vm.symbol_method(aip, sym::ASYNC_ITERATOR, "[Symbol.asyncIterator]", 0, |_, this, _| Ok(this), HIDDEN);
    let fsp = vm.proto_object(P::AsyncFromSync, P::AsyncIterator);
    fn from_sync(vm: &mut Vm, this: Value, args: Args, k: Key) -> Res {
        let p = vm.new_promise();
        let Some(IterData::Wrap(i, next)) = this.to_obj().and_then(|o| o.iter()) else { return Ok(UNDEFINED) };
        let (i, next) = (*i, *next);
        let r = (|| {
            let f = if k == a::NEXT { Some(next) } else { vm.method(i, k)? };
            let r = match f {
                Some(f) => vm.call(f, i, if args.n > 0 { &args.all()[..1] } else { &[] })?,
                None if k == a::RETURN => return Ok(vm.result_object(args.get(0), true)),
                None => {
                    vm.close_iterator(i)?;
                    return vm.type_err("The iterator does not provide a 'throw' method");
                }
            };
            let Some(o) = r.to_obj() else { return vm.type_err("Iterator result is not an object") };
            let d = vm.get(o, a::DONE)?;
            let done = vm.truthy(d);
            let v = vm.get(o, a::VALUE)?;
            let w = vm.promise_of(v);
            let w = if done || k == a::RETURN { w? } else { vm.or_close(i, w)? };
            let ok = vm.native_data("", 1, |vm, _, args| Ok(vm.result_object(args.get(0), vm.data(0) == TRUE)), &[Value::bool(done)]);
            // If the value is a promise that is rejected, the iterator is told.
            let bad = if done || k == a::RETURN {
                UNDEFINED
            } else {
                vm.native_data(
                    "",
                    1,
                    |vm, _, args| {
                        let _ = vm.close_iterator(vm.data(0));
                        Err(args.get(0))
                    },
                    &[i],
                )
            };
            vm.promise_then(w.as_obj(), ok, bad, Value::obj(p));
            Ok(EMPTY)
        })();
        match r {
            Ok(EMPTY) => {}
            Ok(v) => vm.resolve_promise(p, v),
            Err(e) => vm.reject_promise(p, e),
        }
        Ok(Value::obj(p))
    }
    vm.methods_on(
        fsp,
        &[
            ("next", 1, |vm, this, args| from_sync(vm, this, args, a::NEXT)),
            ("return", 1, |vm, this, args| from_sync(vm, this, args, a::RETURN)),
            ("throw", 1, |vm, this, args| from_sync(vm, this, args, a::THROW)),
        ],
    );
}

pub fn setup_generators(vm: &mut Vm) {
    let mut r = vm.realm;
    // Methods of arrays that give iterators.
    let ap = r.proto(P::Array);
    fn array_iter(vm: &mut Vm, this: Value, kind: u8) -> Res {
        let o = vm.to_object(this)?;
        Ok(vm.iter_object(P::ArrayIterator, IterData::Array(Value::obj(o), 0.0, kind)))
    }
    vm.method_on(ap, "keys", 0, |vm, this, _| array_iter(vm, this, 0));
    vm.method_on(ap, "entries", 0, |vm, this, _| array_iter(vm, this, 2));
    r.array_values = vm.method_on(ap, "values", 0, |vm, this, _| array_iter(vm, this, 1));
    vm.put(ap, sym::ITERATOR, r.array_values, HIDDEN);

    let g = vm.proto_object(P::Generator, P::Iterator);
    vm.methods_on(
        g,
        &[
            ("next", 1, |vm, this, args| vm.generator_step(this, NEXT, args.get(0))),
            ("return", 1, |vm, this, args| vm.generator_step(this, RETURN, args.get(0))),
            ("throw", 1, |vm, this, args| vm.generator_step(this, THROW, args.get(0))),
        ],
    );
    vm.tag(g, "Generator");
    let ag = vm.proto_object(P::AsyncGenerator, P::AsyncIterator);
    vm.methods_on(
        ag,
        &[
            ("next", 1, |vm, this, args| vm.async_gen_ask(this, NEXT, args.get(0))),
            ("return", 1, |vm, this, args| vm.async_gen_ask(this, RETURN, args.get(0))),
            ("throw", 1, |vm, this, args| vm.async_gen_ask(this, THROW, args.get(0))),
        ],
    );
    vm.tag(ag, "AsyncGenerator");

    // The constructors of these functions are not global variables.
    let fc = r.ctor(P::Function).as_obj();
    let list: [(P, &str, NativeFn, Option<P>); 3] = [
        (P::GeneratorFunction, "GeneratorFunction", |vm, _, args| vm.function_from(args, false, true), Some(P::Generator)),
        (P::AsyncGeneratorFunction, "AsyncGeneratorFunction", |vm, _, args| vm.function_from(args, true, true), Some(P::AsyncGenerator)),
        (P::AsyncFunction, "AsyncFunction", |vm, _, args| vm.function_from(args, true, false), None),
    ];
    for (p, name, f, inner) in list {
        let n = vm.str(name);
        let c = vm.native_with(n, 1, f, None, true);
        let _ = vm.set_proto(c, Some(fc));
        let proto = r.proto(p);
        vm.put(c, a::PROTOTYPE, Value::obj(proto), 0);
        vm.put(proto, a::CONSTRUCTOR, Value::obj(c), CONFIGURABLE);
        vm.tag(proto, name);
        if let Some(i) = inner {
            let i = r.proto(i);
            vm.put(proto, a::PROTOTYPE, Value::obj(i), CONFIGURABLE);
            vm.put(i, a::CONSTRUCTOR, Value::obj(proto), CONFIGURABLE);
        }
    }
}
