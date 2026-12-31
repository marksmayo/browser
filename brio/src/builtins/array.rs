//! Array.

use crate::atoms::*;
use crate::heap::List;

use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;
use std::cmp::Ordering;

impl Vm {
    /// Are the elements of an array all there, to be used directly?
    #[inline]
    pub fn is_dense(&self, o: Gc<Obj>) -> bool {
        o.class == Class::Array && !o.has(SPARSE | FROZEN | SEALED | FIXED) && o.has(EXTENSIBLE) && o.elems.len() == o.len as usize && self.realm.plain_array_proto(o.proto()) && !o.elems.contains(&EMPTY)
    }
    fn at(&mut self, o: Gc<Obj>, i: f64) -> Res {
        if i < o.elems.len() as f64 && !o.has(EXOTIC) {
            let v = o.elems[i as usize];
            if !v.is_empty() {
                return Ok(v);
            }
        }
        let k = self.key_num(i);
        self.get(o, k)
    }
    fn put_at(&mut self, o: Gc<Obj>, i: f64, v: Value) -> Res<()> {
        let k = self.key_num(i);
        self.set_or_throw(o, k, v)
    }
    fn delete_at(&mut self, o: Gc<Obj>, i: f64) -> Res<()> {
        let k = self.key_num(i);
        if !self.delete(o, k)? {
            return self.type_err(&format!("Cannot delete property '{i}' of object"));
        }
        Ok(())
    }
    fn has_at(&mut self, o: Gc<Obj>, i: f64) -> Res<Option<Value>> {
        if i < o.elems.len() as f64 && !o.has(EXOTIC) {
            let v = o.elems[i as usize];
            if !v.is_empty() {
                return Ok(Some(v));
            }
        }
        let k = self.key_num(i);
        if self.has(o, k)? { self.get(o, k).map(Some) } else { Ok(None) }
    }
    pub fn set_len(&mut self, mut o: Gc<Obj>, n: f64) -> Res<()> {
        if o.class == Class::Array && !o.has(FIXED | SPARSE | SEALED) && n >= o.elems.len() as f64 && n <= u32::MAX as f64 {
            o.len = n as u32;
            return Ok(());
        }
        self.set_or_throw(o, a::LENGTH, Value::num(n))
    }
    /// A new array for the results of a method, of the class that the object wants.
    fn array_species(&mut self, o: Gc<Obj>, n: f64) -> Res<Gc<Obj>> {
        let mut c = UNDEFINED;
        if self.is_array(Value::obj(o))? {
            c = self.get(o, a::CONSTRUCTOR)?;
            if c.is_ctor() {
                let r = self.realm_of(c.as_obj())?;
                if r != self.realm && c == r.ctor(P::Array) {
                    c = UNDEFINED;
                }
            }
            if let Some(x) = c.to_obj() {
                c = self.get(x, sym::SPECIES)?;
                if c.is_null() {
                    c = UNDEFINED;
                }
            }
        }
        if c.is_undef() || c == self.realm.ctor(P::Array) {
            if n > u32::MAX as f64 {
                return self.range_err("Invalid array length");
            }
            let mut a = self.array(Vec::new());
            a.len = n as u32;
            return Ok(a);
        }
        if !c.is_ctor() {
            return self.type_err("object.constructor[Symbol.species] is not a constructor");
        }
        let v = self.make(c, &[Value::num(n)])?;
        Ok(v.as_obj())
    }
    fn callback(&mut self, f: Value) -> Res<Value> {
        if !f.is_callable() { self.not_callable(f) } else { Ok(f) }
    }

    /// Sort values: what throws stops it.
    pub fn sort_values(&mut self, v: Vec<Value>, f: Value) -> Res<Vec<Value>> {
        let gone = v.iter().filter(|x| x.is_undef()).count();
        let mut l = List::from(v.into_iter().filter(|x| !x.is_undef()).collect());
        if f.is_undef() {
            if l.iter().all(|x| x.is_str()) {
                l.sort_by(|x, y| units_cmp(x.as_str().chars(), y.as_str().chars()));
            } else {
                let mut keyed = Vec::new();
                let mut hold = List::new();
                for i in 0..l.len() {
                    let s = self.to_str(l[i])?;
                    hold.push(Value::str(s));
                    keyed.push((s, l[i]));
                }
                keyed.sort_by(|x, y| units_cmp(x.0.chars(), y.0.chars()));
                for (i, k) in keyed.into_iter().enumerate() {
                    l[i] = k.1;
                }
            }
        } else {
            let mut other = List::from(l.clone());
            let n = l.len();
            // Runs of a few by insertion, then merged.
            const RUN: usize = 8;
            for a in (0..n).step_by(RUN) {
                for i in a + 1..(a + RUN).min(n) {
                    let x = l[i];
                    let mut j = i;
                    while j > a && self.sort_cmp(f, l[j - 1], x)? == Ordering::Greater {
                        l[j] = l[j - 1];
                        j -= 1;
                    }
                    l[j] = x;
                }
            }
            let mut w = RUN;
            while w < n {
                for a in (0..n).step_by(w * 2) {
                    let (m, b) = ((a + w).min(n), (a + w * 2).min(n));
                    let (mut i, mut j) = (a, m);
                    if m >= b || self.sort_cmp(f, l[m - 1], l[m])? != Ordering::Greater {
                        other[a..b].copy_from_slice(&l[a..b]);
                        continue;
                    }
                    for k in a..b {
                        if i < m && (j >= b || self.sort_cmp(f, l[i], l[j])? != Ordering::Greater) {
                            other[k] = l[i];
                            i += 1;
                        } else {
                            other[k] = l[j];
                            j += 1;
                        }
                    }
                }
                std::mem::swap(&mut *l, &mut *other);
                w *= 2;
            }
        }
        let mut out = std::mem::take(&mut *l);
        out.extend(std::iter::repeat_n(UNDEFINED, gone));
        Ok(out)
    }
    fn sort_cmp(&mut self, f: Value, x: Value, y: Value) -> Res<Ordering> {
        let r = self.call(f, UNDEFINED, &[x, y])?;
        let n = self.to_num(r)?;
        Ok(n.partial_cmp(&0.0).unwrap_or(Ordering::Equal))
    }

    pub fn join(&mut self, o: Gc<Obj>, sep: Value, locale: bool) -> Res {
        // An array inside itself is left out.
        if self.joining.contains(&o) {
            return Ok(Value::str(self.empty));
        }
        self.joining.push(o);
        let r = self.join_inner(o, sep, locale);
        self.joining.pop();
        r
    }
    fn join_inner(&mut self, o: Gc<Obj>, sep: Value, locale: bool) -> Res {
        self.deeper()?;
        let n = if o.class == Class::Typed { self.typed_len(o).unwrap_or(0) as f64 } else { self.length_of(o)? };
        let sep = if sep.is_undef() { vec![44] } else { self.to_str(sep)?.chars().units() };
        let mut out: Vec<u16> = Vec::new();
        let mut i = 0.0;
        while i < n {
            if i > 0.0 {
                out.extend(&sep);
            }
            let v = self.at(o, i)?;
            if !v.is_nullish() {
                let s = if locale {
                    let k = self.core.intern_str("toLocaleString");
                    let r = self.invoke_method(v, k, &[])?;
                    self.to_str(r)?
                } else {
                    self.to_str(v)?
                };
                match s.chars() {
                    Chars::One(b) => out.extend(b.iter().map(|&c| c as u16)),
                    Chars::Two(u) => out.extend_from_slice(u),
                }
            }
            if out.len() > 1 << 29 {
                return self.range_err("Invalid string length");
            }
            i += 1.0;
        }
        Ok(self.ustr(&out))
    }

    fn flatten(&mut self, to: Gc<Obj>, at: &mut f64, from: Gc<Obj>, depth: f64, f: Option<(Value, Value)>) -> Res<()> {
        self.deeper()?;
        let n = self.length_of(from)?;
        let mut i = 0.0;
        while i < n {
            if let Some(mut v) = self.has_at(from, i)? {
                if let Some((f, this)) = f {
                    v = self.call(f, this, &[v, Value::num(i), Value::obj(from)])?;
                }
                if depth > 0.0 && self.is_array(v)? {
                    self.flatten(to, at, v.as_obj(), depth - 1.0, None)?;
                } else {
                    let k = self.key_num(*at);
                    self.create_or_throw(to, k, v)?;
                    *at += 1.0;
                }
            }
            i += 1.0;
        }
        Ok(())
    }
}

pub fn units_cmp(x: Chars, y: Chars) -> Ordering {
    match (x, y) {
        (Chars::One(p), Chars::One(q)) => p.cmp(q),
        _ => x.iter().cmp(y.iter()),
    }
}

/// Go over the elements with a function: `holes` counts those not there as undefined.
fn each(vm: &mut Vm, this: Value, args: Args, holes: bool, f: impl FnMut(&mut Vm, f64, Value, Value) -> Res<bool>) -> Res<()> {
    let o = vm.to_object(this)?;
    let n = vm.length_of(o)?;
    each_of(vm, o, n, args, holes, f)
}
fn each_of(vm: &mut Vm, o: Gc<Obj>, n: f64, args: Args, holes: bool, mut f: impl FnMut(&mut Vm, f64, Value, Value) -> Res<bool>) -> Res<()> {
    let cb = vm.callback(args.get(0))?;
    let mut i = 0.0;
    while i < n {
        let v = if holes { Some(vm.at(o, i)?) } else { vm.has_at(o, i)? };
        if let Some(v) = v {
            let r = vm.call(cb, args.get(1), &[v, Value::num(i), Value::obj(o)])?;
            if !f(vm, i, v, r)? {
                break;
            }
        }
        i += 1.0;
    }
    Ok(())
}
fn find_last(vm: &mut Vm, this: Value, args: Args) -> Res<(f64, Value)> {
    let o = vm.to_object(this)?;
    let mut i = vm.length_of(o)?;
    let cb = vm.callback(args.get(0))?;
    while i > 0.0 {
        i -= 1.0;
        let v = vm.at(o, i)?;
        let r = vm.call(cb, args.get(1), &[v, Value::num(i), Value::obj(o)])?;
        if vm.truthy(r) {
            return Ok((i, v));
        }
    }
    Ok((-1.0, UNDEFINED))
}
fn reduce(vm: &mut Vm, this: Value, args: Args, right: bool) -> Res {
    let o = vm.to_object(this)?;
    let n = vm.length_of(o)?;
    let cb = vm.callback(args.get(0))?;
    let mut acc = if args.n > 1 { Some(args.get(1)) } else { None };
    let mut k = 0.0;
    while k < n {
        let i = if right { n - 1.0 - k } else { k };
        k += 1.0;
        if let Some(v) = vm.has_at(o, i)? {
            acc = Some(match acc {
                Some(x) => vm.call(cb, UNDEFINED, &[x, v, Value::num(i), Value::obj(o)])?,
                None => v,
            });
        }
    }
    match acc {
        Some(v) => Ok(v),
        None => vm.type_err("Reduce of empty array with no initial value"),
    }
}

pub fn setup(vm: &mut Vm) {
    let mut r = vm.realm;
    let up = r.proto(P::Object);
    let p = vm.object_of(Class::Array, Some(up), Data::None);
    r.set_proto(P::Array, p);
    r.array_shape = vm.root_shape(Some(p));
    let s = vm.transition(r.array_shape, a::INDEX, ALL);
    let s = vm.transition(s, a::INPUT, ALL);
    r.match_shape = vm.transition(s, a::GROUPS, ALL);
    let c = vm.constructor(P::Array, "Array", 1, |vm, _, args| {
        let nt = if vm.new_target.is_undef() { vm.callee } else { vm.new_target };
        let mut o = if nt == vm.callee { vm.array(Vec::new()) } else { vm.object_for(nt, P::Array, Class::Array, Data::None)? };
        if args.n == 1 && args.get(0).is_num() {
            let n = args.get(0).as_num();
            if n < 0.0 || n != n.trunc() || n > u32::MAX as f64 {
                return vm.range_err("Invalid array length");
            }
            o.len = n as u32;
            if n < 100_000.0 {
                o.elems = vec![EMPTY; n as usize];
            }
        } else {
            o.elems = args.all().to_vec();
            o.len = args.n as u32;
        }
        Ok(Value::obj(o))
    });
    vm.species_on(c);
    vm.methods_on(
        c,
        &[
            ("isArray", 1, |vm, _, args| vm.is_array(args.get(0)).map(Value::bool)),
            ("of", 0, |vm, this, args| {
                let o = if this.is_ctor() { vm.make(this, &[Value::int(args.n as i32)])?.as_obj() } else { vm.array(Vec::new()) };
                for (i, &v) in args.all().iter().enumerate() {
                    vm.create_or_throw(o, Key::index(i as u32), v)?;
                }
                vm.set_len(o, args.n as f64)?;
                Ok(Value::obj(o))
            }),
            ("from", 1, |vm, this, args| {
                let (src, f, that) = (args.get(0), args.get(1), args.get(2));
                if !f.is_undef() {
                    vm.callback(f)?;
                }
                if vm.method(src, sym::ITERATOR)?.is_some() {
                    let o = if this.is_ctor() { vm.make(this, &[])?.as_obj() } else { vm.array(Vec::new()) };
                    let mut i = 0;
                    vm.iterate(src, |vm, mut v| {
                        if !f.is_undef() {
                            v = vm.call(f, that, &[v, Value::int(i as i32)])?;
                        }
                        vm.create_or_throw(o, Key::index(i), v)?;
                        i += 1;
                        Ok(())
                    })?;
                    vm.set_len(o, i as f64)?;
                    return Ok(Value::obj(o));
                }
                let s = vm.to_object(src)?;
                let n = vm.length_of(s)?;
                let o = if this.is_ctor() { vm.make(this, &[Value::num(n)])?.as_obj() } else { vm.array(Vec::new()) };
                let mut i = 0.0;
                while i < n {
                    let mut v = vm.at(s, i)?;
                    if !f.is_undef() {
                        v = vm.call(f, that, &[v, Value::num(i)])?;
                    }
                    let k = vm.key_num(i);
                    vm.create_or_throw(o, k, v)?;
                    i += 1.0;
                }
                vm.set_len(o, n)?;
                Ok(Value::obj(o))
            }),
        ],
    );
    vm.methods_on(
        p,
        &[
            ("at", 1, |vm, this, args| {
                let o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                let i = vm.to_int(args.get(0))?;
                let i = if i < 0.0 { n + i } else { i };
                if i < 0.0 || i >= n { Ok(UNDEFINED) } else { vm.at(o, i) }
            }),
            ("concat", 1, |vm, this, args| {
                let o = vm.to_object(this)?;
                let out = vm.array_species(o, 0.0)?;
                let mut n = 0.0;
                for i in 0..=args.n {
                    let v = if i == 0 { Value::obj(o) } else { args.get(i - 1) };
                    let mut spread = false;
                    if let Some(x) = v.to_obj() {
                        let s = vm.get(x, sym::IS_CONCAT_SPREADABLE)?;
                        spread = if s.is_undef() { vm.is_array(v)? } else { vm.truthy(s) };
                    }
                    if !spread {
                        let k = vm.key_num(n);
                        vm.create_or_throw(out, k, v)?;
                        n += 1.0;
                        continue;
                    }
                    let x = v.as_obj();
                    if vm.is_dense(x) && out.class == Class::Array && !out.has(SPARSE) && out.elems.len() as f64 == n && x != out {
                        let mut out = out;
                        out.elems.extend_from_slice(&x.elems);
                        vm.core.heap.since += x.elems.len() * 8;
                        n += x.elems.len() as f64;
                        out.len = n as u32;
                        continue;
                    }
                    let len = vm.length_of(x)?;
                    if n + len > 9007199254740991.0 {
                        return vm.type_err("Invalid array length");
                    }
                    let mut i = 0.0;
                    while i < len {
                        if let Some(v) = vm.has_at(x, i)? {
                            let k = vm.key_num(n + i);
                            vm.create_or_throw(out, k, v)?;
                        }
                        i += 1.0;
                    }
                    n += len;
                }
                vm.set_len(out, n)?;
                Ok(Value::obj(out))
            }),
            ("copyWithin", 2, |vm, this, args| {
                let o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                let mut to = vm.to_pos(args.get(0), n, 0.0)?;
                let mut from = vm.to_pos(args.get(1), n, 0.0)?;
                let end = vm.to_pos(args.get(2), n, n)?;
                let mut count = (end - from).min(n - to);
                let mut by = 1.0;
                if from < to && to < from + count {
                    by = -1.0;
                    from += count - 1.0;
                    to += count - 1.0;
                }
                while count > 0.0 {
                    match vm.has_at(o, from)? {
                        Some(v) => vm.put_at(o, to, v)?,
                        None => vm.delete_at(o, to)?,
                    }
                    from += by;
                    to += by;
                    count -= 1.0;
                }
                Ok(Value::obj(o))
            }),
            ("every", 1, |vm, this, args| {
                let mut ok = true;
                each(vm, this, args, false, |vm, _, _, r| {
                    ok = vm.truthy(r);
                    Ok(ok)
                })?;
                Ok(Value::bool(ok))
            }),
            ("fill", 1, |vm, this, args| {
                let mut o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                let mut i = vm.to_pos(args.get(1), n, 0.0)?;
                let end = vm.to_pos(args.get(2), n, n)?;
                if o.class == Class::Array && i == 0.0 && end == n && n == o.len as f64 && n < 5e7 && !o.has(SPARSE | FROZEN | SEALED) && o.has(EXTENSIBLE) {
                    o.elems.clear();
                    o.elems.resize(n as usize, args.get(0));
                    vm.core.heap.since += n as usize * 8;
                    return Ok(Value::obj(o));
                }
                while i < end {
                    vm.put_at(o, i, args.get(0))?;
                    i += 1.0;
                }
                Ok(Value::obj(o))
            }),
            ("filter", 1, |vm, this, args| {
                let o = vm.to_object(this)?;
                let len = vm.length_of(o)?;
                vm.callback(args.get(0))?;
                let out = vm.array_species(o, 0.0)?;
                let mut n = 0.0;
                each_of(vm, o, len, args, false, |vm, _, v, r| {
                    if vm.truthy(r) {
                        let k = vm.key_num(n);
                        vm.create_or_throw(out, k, v)?;
                        n += 1.0;
                    }
                    Ok(true)
                })?;
                Ok(Value::obj(out))
            }),
            ("find", 1, |vm, this, args| {
                let mut out = UNDEFINED;
                each(vm, this, args, true, |vm, _, v, r| {
                    let y = vm.truthy(r);
                    if y {
                        out = v;
                    }
                    Ok(!y)
                })?;
                Ok(out)
            }),
            ("findIndex", 1, |vm, this, args| {
                let mut out = -1.0;
                each(vm, this, args, true, |vm, i, _, r| {
                    let y = vm.truthy(r);
                    if y {
                        out = i;
                    }
                    Ok(!y)
                })?;
                Ok(Value::num(out))
            }),
            ("findLast", 1, |vm, this, args| find_last(vm, this, args).map(|x| x.1)),
            ("findLastIndex", 1, |vm, this, args| find_last(vm, this, args).map(|x| Value::num(x.0))),
            ("flat", 0, |vm, this, args| {
                let o = vm.to_object(this)?;
                let _ = vm.length_of(o)?;
                let d = if args.get(0).is_undef() { 1.0 } else { vm.to_int(args.get(0))? };
                let out = vm.array_species(o, 0.0)?;
                vm.flatten(out, &mut 0.0, o, d, None)?;
                Ok(Value::obj(out))
            }),
            ("flatMap", 1, |vm, this, args| {
                let o = vm.to_object(this)?;
                let _ = vm.length_of(o)?;
                vm.callback(args.get(0))?;
                let out = vm.array_species(o, 0.0)?;
                vm.flatten(out, &mut 0.0, o, 1.0, Some((args.get(0), args.get(1))))?;
                Ok(Value::obj(out))
            }),
            ("forEach", 1, |vm, this, args| {
                each(vm, this, args, false, |_, _, _, _| Ok(true))?;
                Ok(UNDEFINED)
            }),
            ("includes", 1, |vm, this, args| {
                let o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                let mut i = vm.to_pos(args.get(1), n, 0.0)?;
                while i < n {
                    let v = vm.at(o, i)?;
                    if vm.same_value_zero(v, args.get(0)) {
                        return Ok(TRUE);
                    }
                    i += 1.0;
                }
                Ok(FALSE)
            }),
            ("indexOf", 1, |vm, this, args| {
                let o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                let mut i = vm.to_pos(args.get(1), n, 0.0)?;
                while i < n {
                    if let Some(v) = vm.has_at(o, i)? {
                        if vm.strict_eq(v, args.get(0)) {
                            return Ok(Value::num(i));
                        }
                    }
                    i += 1.0;
                }
                Ok(Value::int(-1))
            }),
            ("join", 1, |vm, this, args| {
                let o = vm.to_object(this)?;
                vm.join(o, args.get(0), false)
            }),
            ("lastIndexOf", 1, |vm, this, args| {
                let o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                if n == 0.0 {
                    return Ok(Value::int(-1));
                }
                let from = if args.n > 1 { vm.to_int(args.get(1))? } else { n - 1.0 };
                let mut i = if from < 0.0 { n + from } else { from.min(n - 1.0) };
                while i >= 0.0 {
                    if let Some(v) = vm.has_at(o, i)? {
                        if vm.strict_eq(v, args.get(0)) {
                            return Ok(Value::num(i));
                        }
                    }
                    i -= 1.0;
                }
                Ok(Value::int(-1))
            }),
            ("map", 1, |vm, this, args| {
                let o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                vm.callback(args.get(0))?;
                let out = vm.array_species(o, n)?;
                each_of(vm, o, n, args, false, |vm, i, _, r| {
                    let k = vm.key_num(i);
                    vm.create_or_throw(out, k, r)?;
                    Ok(true)
                })?;
                Ok(Value::obj(out))
            }),
            ("pop", 0, |vm, this, _| {
                let mut o = vm.to_object(this)?;
                if vm.is_dense_end(o) {
                    let v = o.elems.pop();
                    o.len = o.elems.len() as u32;
                    return Ok(v.unwrap_or(UNDEFINED));
                }
                let n = vm.length_of(o)?;
                if n == 0.0 {
                    vm.set_or_throw(o, a::LENGTH, Value::int(0))?;
                    return Ok(UNDEFINED);
                }
                let v = vm.at(o, n - 1.0)?;
                vm.delete_at(o, n - 1.0)?;
                vm.set_or_throw(o, a::LENGTH, Value::num(n - 1.0))?;
                Ok(v)
            }),
            ("push", 1, |vm, this, args| {
                let mut o = vm.to_object(this)?;
                if vm.is_dense_end(o) {
                    if o.elems.capacity() < o.elems.len() + args.n {
                        vm.core.heap.since += o.elems.len() * 8 + 32;
                    }
                    o.elems.extend_from_slice(args.all());
                    o.len = o.elems.len() as u32;
                    return Ok(Value::int(o.len as i32));
                }
                let mut n = vm.length_of(o)?;
                if n + args.n as f64 > 9007199254740991.0 {
                    return vm.type_err("Pushing elements past 2 ** 53 - 1");
                }
                for &v in args.all() {
                    vm.put_at(o, n, v)?;
                    n += 1.0;
                }
                vm.set_or_throw(o, a::LENGTH, Value::num(n))?;
                Ok(Value::num(n))
            }),
            ("reduce", 1, |vm, this, args| reduce(vm, this, args, false)),
            ("reduceRight", 1, |vm, this, args| reduce(vm, this, args, true)),
            ("reverse", 0, |vm, this, _| {
                let mut o = vm.to_object(this)?;
                if vm.is_dense(o) {
                    o.elems.reverse();
                    return Ok(Value::obj(o));
                }
                let n = vm.length_of(o)?;
                let mut i = 0.0;
                while i < (n / 2.0).floor() {
                    let j = n - 1.0 - i;
                    let (x, y) = (vm.has_at(o, i)?, vm.has_at(o, j)?);
                    for (at, v) in [(i, y), (j, x)] {
                        match v {
                            Some(v) => vm.put_at(o, at, v)?,
                            None => vm.delete_at(o, at)?,
                        }
                    }
                    i += 1.0;
                }
                Ok(Value::obj(o))
            }),
            ("shift", 0, |vm, this, _| {
                let mut o = vm.to_object(this)?;
                if vm.is_dense(o) {
                    if o.elems.is_empty() {
                        return Ok(UNDEFINED);
                    }
                    let v = o.elems.remove(0);
                    o.len -= 1;
                    return Ok(v);
                }
                let n = vm.length_of(o)?;
                if n == 0.0 {
                    vm.set_or_throw(o, a::LENGTH, Value::int(0))?;
                    return Ok(UNDEFINED);
                }
                let first = vm.at(o, 0.0)?;
                let mut i = 1.0;
                while i < n {
                    match vm.has_at(o, i)? {
                        Some(v) => vm.put_at(o, i - 1.0, v)?,
                        None => vm.delete_at(o, i - 1.0)?,
                    }
                    i += 1.0;
                }
                vm.delete_at(o, n - 1.0)?;
                vm.set_or_throw(o, a::LENGTH, Value::num(n - 1.0))?;
                Ok(first)
            }),
            ("slice", 2, |vm, this, args| {
                let o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                let mut i = vm.to_pos(args.get(0), n, 0.0)?;
                let end = vm.to_pos(args.get(1), n, n)?;
                let out = vm.array_species(o, (end - i).max(0.0))?;
                if vm.is_dense(o) && out.class == Class::Array && out.elems.is_empty() && !out.has(SPARSE | FIXED) && end <= o.elems.len() as f64 {
                    let mut out = out;
                    if i < end {
                        out.elems = o.elems[i as usize..end as usize].to_vec();
                        vm.core.heap.since += out.elems.len() * 8;
                    }
                    out.len = out.elems.len() as u32;
                    return Ok(Value::obj(out));
                }
                let mut to = 0.0;
                while i < end {
                    if let Some(v) = vm.has_at(o, i)? {
                        let k = vm.key_num(to);
                        vm.create_or_throw(out, k, v)?;
                    }
                    i += 1.0;
                    to += 1.0;
                }
                vm.set_len(out, to)?;
                Ok(Value::obj(out))
            }),
            ("some", 1, |vm, this, args| {
                let mut any = false;
                each(vm, this, args, false, |vm, _, _, r| {
                    any = vm.truthy(r);
                    Ok(!any)
                })?;
                Ok(Value::bool(any))
            }),
            ("sort", 1, |vm, this, args| {
                let f = args.get(0);
                if !f.is_undef() && !f.is_callable() {
                    return vm.type_err("The comparison function must be either a function or undefined");
                }
                let o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                let mut l = List::new();
                let mut i = 0.0;
                while i < n {
                    if let Some(v) = vm.has_at(o, i)? {
                        l.push(v);
                    }
                    i += 1.0;
                }
                let v = std::mem::take(&mut *l);
                let v = List::from(vm.sort_values(v, f)?);
                if vm.is_dense(o) && o.elems.len() == v.len() {
                    let mut o = o;
                    o.elems.copy_from_slice(&v);
                    return Ok(Value::obj(o));
                }
                for (i, &x) in v.iter().enumerate() {
                    vm.put_at(o, i as f64, x)?;
                }
                let mut i = v.len() as f64;
                while i < n {
                    if vm.has_at(o, i)?.is_some() {
                        vm.delete_at(o, i)?;
                    }
                    i += 1.0;
                }
                Ok(Value::obj(o))
            }),
            ("splice", 2, |vm, this, args| {
                let mut o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                let at = vm.to_pos(args.get(0), n, 0.0)?;
                let cut = match args.n {
                    0 => 0.0,
                    1 => n - at,
                    _ => vm.to_int(args.get(1))?.clamp(0.0, n - at),
                };
                let add = args.from(2);
                if n + add.len() as f64 - cut > 9007199254740991.0 {
                    return vm.type_err("Invalid array length");
                }
                let out = vm.array_species(o, cut)?;
                if vm.is_dense(o) && n == o.elems.len() as f64 && out.class == Class::Array && out.elems.is_empty() && !out.has(SPARSE | FIXED) {
                    let mut out = out;
                    out.elems = o.elems.splice(at as usize..(at + cut) as usize, add.iter().copied()).collect();
                    out.len = out.elems.len() as u32;
                    o.len = o.elems.len() as u32;
                    vm.core.heap.since += (out.elems.len() + add.len()) * 8;
                    return Ok(Value::obj(out));
                }
                let mut i = 0.0;
                while i < cut {
                    if let Some(v) = vm.has_at(o, at + i)? {
                        let k = vm.key_num(i);
                        vm.create_or_throw(out, k, v)?;
                    }
                    i += 1.0;
                }
                vm.set_len(out, cut)?;
                let new = add.len() as f64;
                let shift = |vm: &mut Vm, i: f64| match vm.has_at(o, i + cut)? {
                    Some(v) => vm.put_at(o, i + new, v),
                    None => vm.delete_at(o, i + new),
                };
                if new < cut {
                    let mut i = at;
                    while i < n - cut {
                        shift(vm, i)?;
                        i += 1.0;
                    }
                    let mut i = n;
                    while i > n - cut + new {
                        i -= 1.0;
                        vm.delete_at(o, i)?;
                    }
                } else if new > cut {
                    let mut i = n - cut;
                    while i > at {
                        i -= 1.0;
                        shift(vm, i)?;
                    }
                }
                for (i, &v) in add.iter().enumerate() {
                    vm.put_at(o, at + i as f64, v)?;
                }
                vm.set_or_throw(o, a::LENGTH, Value::num(n - cut + new))?;
                Ok(Value::obj(out))
            }),
            ("toLocaleString", 0, |vm, this, _| {
                let o = vm.to_object(this)?;
                vm.join(o, UNDEFINED, true)
            }),
            ("toReversed", 0, |vm, this, _| {
                let mut l = copy(vm, this)?;
                l.reverse();
                Ok(Value::obj(vm.array(l)))
            }),
            ("toSorted", 1, |vm, this, args| {
                let f = args.get(0);
                if !f.is_undef() && !f.is_callable() {
                    return vm.type_err("The comparison function must be either a function or undefined");
                }
                let l = copy(vm, this)?;
                let l = vm.sort_values(l, f)?;
                Ok(Value::obj(vm.array(l)))
            }),
            ("toSpliced", 2, |vm, this, args| {
                let o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                let at = vm.to_pos(args.get(0), n, 0.0)?;
                let cut = match args.n {
                    0 => 0.0,
                    1 => n - at,
                    _ => vm.to_int(args.get(1))?.clamp(0.0, n - at),
                };
                let mut l = copy(vm, Value::obj(o))?;
                l.splice(at as usize..(at + cut) as usize, args.from(2).iter().copied());
                Ok(Value::obj(vm.array(l)))
            }),
            ("toString", 0, |vm, this, _| {
                let o = vm.to_object(this)?;
                let f = vm.get(o, a::JOIN)?;
                if f.is_callable() { vm.call(f, Value::obj(o), &[]) } else { crate::builtins::object::object_text(vm, this, Args::of(&[])) }
            }),
            ("unshift", 1, |vm, this, args| {
                let mut o = vm.to_object(this)?;
                if vm.is_dense(o) {
                    o.elems.splice(0..0, args.all().iter().copied());
                    o.len = o.elems.len() as u32;
                    return Ok(Value::int(o.len as i32));
                }
                let n = vm.length_of(o)?;
                let add = args.n as f64;
                if add > 0.0 {
                    if n + add > 9007199254740991.0 {
                        return vm.type_err("Invalid array length");
                    }
                    let mut i = n;
                    while i > 0.0 {
                        i -= 1.0;
                        match vm.has_at(o, i)? {
                            Some(v) => vm.put_at(o, i + add, v)?,
                            None => vm.delete_at(o, i + add)?,
                        }
                    }
                    for (i, &v) in args.all().iter().enumerate() {
                        vm.put_at(o, i as f64, v)?;
                    }
                }
                vm.set_or_throw(o, a::LENGTH, Value::num(n + add))?;
                Ok(Value::num(n + add))
            }),
            ("with", 2, |vm, this, args| {
                let o = vm.to_object(this)?;
                let n = vm.length_of(o)?;
                let i = vm.to_int(args.get(0))?;
                let i = if i < 0.0 { n + i } else { i };
                if i < 0.0 || i >= n {
                    return vm.range_err("Invalid index");
                }
                let mut l = copy(vm, Value::obj(o))?;
                l[i as usize] = args.get(1);
                Ok(Value::obj(vm.array(l)))
            }),
        ],
    );
    fn copy(vm: &mut Vm, this: Value) -> Res<Vec<Value>> {
        let o = vm.to_object(this)?;
        let n = vm.length_of(o)?;
        if n > u32::MAX as f64 {
            return vm.range_err("Invalid array length");
        }
        let mut l = List::new();
        let mut i = 0.0;
        while i < n {
            let v = vm.at(o, i)?;
            l.push(v);
            i += 1.0;
        }
        Ok(std::mem::take(&mut *l))
    }
    let u = vm.object_of(Class::Object, None, Data::None);
    for n in ["at", "copyWithin", "entries", "fill", "find", "findIndex", "findLast", "findLastIndex", "flat", "flatMap", "includes", "keys", "toReversed", "toSorted", "toSpliced", "values"] {
        vm.put_name(u, n, TRUE, ALL);
    }
    vm.put(p, sym::UNSCOPABLES, Value::obj(u), CONFIGURABLE);
}

impl Vm {
    /// Can elements be added and taken away at the end without a look at anything else?
    #[inline]
    fn is_dense_end(&self, o: Gc<Obj>) -> bool {
        o.class == Class::Array && !o.has(SPARSE | FROZEN | SEALED | FIXED) && o.has(EXTENSIBLE) && o.elems.len() == o.len as usize && o.elems.last().is_none_or(|v| !v.is_empty()) && self.realm.plain_array_proto(o.proto())
    }
}
