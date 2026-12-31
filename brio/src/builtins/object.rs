//! Object, Function, Error, Symbol, Boolean and the functions of the global object.

use crate::ast::*;
use crate::atoms::*;
use crate::code::Code;
use crate::object::*;
use crate::parser::Options;
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;
use std::rc::Rc;

impl Vm {
    pub fn to_desc(&mut self, v: Value) -> Res<Desc> {
        let Some(o) = v.to_obj() else {
            let s = self.show(v);
            return self.type_err(&format!("Property description must be an object: {s}"));
        };
        let mut d = Desc { value: UNDEFINED, get: UNDEFINED, set: UNDEFINED, flags: 0, has: 0 };
        for (k, h, f) in [(a::ENUMERABLE, HAS_ENUMERABLE, ENUMERABLE), (a::CONFIGURABLE, HAS_CONFIGURABLE, CONFIGURABLE)] {
            if self.has(o, k)? {
                let v = self.get(o, k)?;
                d.has |= h;
                d.flags |= if self.truthy(v) { f } else { 0 };
            }
        }
        if self.has(o, a::VALUE)? {
            d.value = self.get(o, a::VALUE)?;
            d.has |= HAS_VALUE;
        }
        if self.has(o, a::WRITABLE)? {
            let v = self.get(o, a::WRITABLE)?;
            d.has |= HAS_WRITABLE;
            d.flags |= if self.truthy(v) { WRITABLE } else { 0 };
        }
        for (k, h) in [(a::GET, HAS_GET), (a::SET, HAS_SET)] {
            if self.has(o, k)? {
                let f = self.get(o, k)?;
                if !f.is_undef() && !f.is_callable() {
                    let s = self.show(f);
                    return self.type_err(&format!("Getter or setter must be a function: {s}"));
                }
                d.has |= h;
                if h == HAS_GET { d.get = f } else { d.set = f }
            }
        }
        if d.is_accessor() && d.is_data() {
            return self.type_err("Invalid property descriptor. Cannot both specify accessors and a value or writable attribute");
        }
        Ok(d)
    }
    pub fn from_desc(&mut self, d: Option<Desc>) -> Value {
        let Some(d) = d else { return UNDEFINED };
        let o = self.object();
        if d.is_accessor() {
            if d.has & HAS_GET != 0 {
                self.put(o, a::GET, d.get, ALL);
            }
            if d.has & HAS_SET != 0 {
                self.put(o, a::SET, d.set, ALL);
            }
        } else {
            if d.has & HAS_VALUE != 0 {
                self.put(o, a::VALUE, d.value, ALL);
            }
            if d.has & HAS_WRITABLE != 0 {
                self.put(o, a::WRITABLE, Value::bool(d.flags & WRITABLE != 0), ALL);
            }
        }
        if d.has & HAS_ENUMERABLE != 0 {
            self.put(o, a::ENUMERABLE, Value::bool(d.flags & ENUMERABLE != 0), ALL);
        }
        if d.has & HAS_CONFIGURABLE != 0 {
            self.put(o, a::CONFIGURABLE, Value::bool(d.flags & CONFIGURABLE != 0), ALL);
        }
        Value::obj(o)
    }
    fn define_all(&mut self, o: Gc<Obj>, props: Value) -> Res<()> {
        let p = self.to_object(props)?;
        let mut list = Vec::new();
        let mut hold = crate::heap::List::new();
        for k in self.own_keys(p)? {
            if self.get_own(p, k)?.is_some_and(|d| d.flags & ENUMERABLE != 0) {
                let v = self.get(p, k)?;
                let d = self.to_desc(v)?;
                hold.extend([d.value, d.get, d.set]);
                list.push((k, d));
            }
        }
        for (k, d) in list {
            self.define_or_throw(o, k, d)?;
        }
        Ok(())
    }
    /// The own names that are listed, with what is asked for of keys and values.
    pub fn listed(&mut self, o: Gc<Obj>, keys: bool, values: bool) -> Res<Vec<Value>> {
        let mut out = crate::heap::List::new();
        for k in self.own_keys(o)? {
            if self.core.is_symbol(k) || self.get_own(o, k)?.is_none_or(|d| d.flags & ENUMERABLE == 0) {
                continue;
            }
            let name = if keys { self.key_value(k) } else { UNDEFINED };
            if !values {
                out.push(name);
                continue;
            }
            let v = self.get(o, k)?;
            out.push(if keys { Value::obj(self.array(vec![name, v])) } else { v });
        }
        Ok(std::mem::take(&mut *out))
    }
    /// Put values into groups by what a function says of them.
    pub fn group(&mut self, items: Value, f: Value, map: bool) -> Res<Vec<(Value, Gc<Obj>)>> {
        if items.is_nullish() {
            return self.type_err("Cannot group undefined or null");
        }
        if !f.is_callable() {
            return self.not_callable(f).map(|_| Vec::new());
        }
        let mut out: Vec<(Value, Gc<Obj>)> = Vec::new();
        let mut hold = crate::heap::List::new();
        let mut n = 0;
        self.iterate(items, |vm, v| {
            let mut k = vm.call(f, UNDEFINED, &[v, Value::int(n)])?;
            n += 1;
            if !map {
                let key = vm.to_key(k)?;
                k = vm.key_value(key);
            } else if k.is_num() && k.as_num() == 0.0 {
                k = Value::int(0);
            }
            let mut a = match out.iter().find(|x| vm.same_value_zero(x.0, k)) {
                Some(x) => x.1,
                None => {
                    let a = vm.array(Vec::new());
                    hold.extend([k, Value::obj(a)]);
                    out.push((k, a));
                    a
                }
            };
            a.elems.push(v);
            a.len += 1;
            Ok(())
        })?;
        // The caller puts them away before anything can be collected.
        Ok(out)
    }

    /// What `Function` and its like do: make a function from text.
    pub fn function_from(&mut self, args: Args, is_async: bool, is_gen: bool) -> Res {
        let n = args.n;
        let mut params = Vec::new();
        for i in 0..n.saturating_sub(1) {
            if i > 0 {
                params.push(44);
            }
            params.extend(self.to_str(args.get(i))?.chars().iter());
        }
        let body = if n > 0 { self.to_str(args.get(n - 1))?.chars().units() } else { Vec::new() };
        let head = format!("{}function{} anonymous(", if is_async { "async " } else { "" }, if is_gen { "*" } else { "" });
        // Each part has to make sense by itself.
        let full = |p: &[u16], b: &[u16]| -> Vec<u16> { "(".encode_utf16().chain(head.encode_utf16()).chain(p.iter().copied()).chain("\n) {\n".encode_utf16()).chain(b.iter().copied()).chain("\n})".encode_utf16()).collect() };
        let opts = || Options { module: false, strict: false, outer: None, eval: false };
        self.parse(full(&params, &[]), "anonymous", opts())?;
        self.parse(full(&[], &body), "anonymous", opts())?;
        let p = self.parse(full(&params, &body), "anonymous", opts())?;
        let f = match p.main.as_ref().and_then(|m| m.body.first()) {
            Some(Stmt::Expr(Expr::Func(f))) => f.clone(),
            _ => return self.syntax_err("Unexpected token ')'"),
        };
        let nt = self.new_target;
        let f = self.closure(Rc::new(Code::new(f, p)), UNDEFINED);
        if nt.is_obj() {
            let proto = self.get(nt.as_obj(), a::PROTOTYPE)?;
            let usual = match (is_async, is_gen) {
                (false, false) => P::Function,
                (false, true) => P::GeneratorFunction,
                (true, false) => P::AsyncFunction,
                _ => P::AsyncGeneratorFunction,
            };
            let proto = match proto.to_obj() {
                Some(p) => p,
                None => self.realm_of(nt.as_obj())?.proto(usual),
            };
            self.set_proto(f, Some(proto))?;
        }
        Ok(Value::obj(f))
    }

    pub fn function_text(&mut self, v: Value) -> Res {
        let Some(o) = v.to_obj().filter(|o| o.has(CALLABLE)) else { return self.incompatible("Function.prototype.toString", v) };
        if let Some(c) = o.closure() {
            let f = &c.code.func;
            let text = c.code.program.source.text[f.start as usize..f.end as usize].to_vec();
            return Ok(self.ustr(&text));
        }
        let n = match self.plain_own(o, a::NAME) {
            Some(d) if d.value.is_str() => d.value.as_str().to_string(),
            _ => String::new(),
        };
        Ok(self.str(&format!("function {n}() {{ [native code] }}")))
    }

    pub fn array_like(&mut self, v: Value) -> Res<Vec<Value>> {
        let Some(o) = v.to_obj() else { return self.type_err("CreateListFromArrayLike called on non-object") };
        if o.class == Class::Array && !o.has(SPARSE) && o.elems.len() == o.len as usize && !o.elems.contains(&EMPTY) {
            return Ok(o.elems.clone());
        }
        // `arguments` as it was made, but for what was written to its elements.
        if o.class == Class::Arguments
            && !o.has(EXOTIC | SPARSE)
            && (o.shape == self.realm.args_callee_shape || matches!(o.shape.find(a::LENGTH), Some((0, f)) if f & ACCESSOR == 0))
            && o.slot(0) == Value::int(o.elems.len() as i32)
            && !o.elems.contains(&EMPTY)
        {
            return Ok(o.elems.clone());
        }
        let n = self.length_of(o)?;
        if n > 1e7 {
            return self.range_err("Invalid array length");
        }
        let mut out = crate::heap::List::new();
        for i in 0..n as u32 {
            let v = self.get(o, Key::index(i))?;
            out.push(v);
        }
        Ok(std::mem::take(&mut *out))
    }
}

fn error_ctor(vm: &mut Vm, args: Args, kind: P) -> Res {
    let nt = if vm.new_target.is_undef() { vm.callee } else { vm.new_target };
    let o = vm.object_for(nt, kind, Class::Error, Data::None)?;
    let i = if kind == P::AggregateError { 1 } else { 0 };
    let mut msg = None;
    if !args.get(i).is_undef() {
        let s = vm.to_str(args.get(i))?;
        msg = Some(s.to_string());
        vm.capture_stack(o, msg.as_deref());
        vm.put(o, a::MESSAGE, Value::str(s), HIDDEN);
    }
    if msg.is_none() {
        vm.capture_stack(o, None);
    }
    if let Some(opts) = args.get(i + 1).to_obj() {
        if vm.has(opts, a::CAUSE)? {
            let c = vm.get(opts, a::CAUSE)?;
            vm.put(o, a::CAUSE, c, HIDDEN);
        }
    }
    if kind == P::AggregateError {
        let mut l = crate::heap::List::new();
        vm.iterate(args.get(0), |_, v| {
            l.push(v);
            Ok(())
        })?;
        let arr = vm.array(std::mem::take(&mut *l));
        vm.put(o, a::ERRORS, Value::obj(arr), HIDDEN);
    }
    Ok(Value::obj(o))
}

fn uri_encode(vm: &mut Vm, v: Value, keep: &str) -> Res {
    let s = vm.to_str(v)?;
    let mut out = String::new();
    for c in char::decode_utf16(s.chars().iter()) {
        let Ok(c) = c else { return Err(vm.error(P::URIError, "URI malformed")) };
        if c.is_ascii_alphanumeric() || keep.contains(c) {
            out.push(c);
        } else {
            let mut b = [0; 4];
            for x in c.encode_utf8(&mut b).bytes() {
                out.push_str(&format!("%{x:02X}"));
            }
        }
    }
    Ok(vm.str(&out))
}
fn uri_decode(vm: &mut Vm, v: Value, keep: &str) -> Res {
    let s = vm.to_str(v)?.chars();
    let mut out: Vec<u16> = Vec::new();
    let hex = |i: usize| -> Option<u8> {
        if i + 3 > s.len() {
            return None;
        }
        let d = |c: u16| char::from_u32(c as u32).and_then(|c| c.to_digit(16));
        if s.at(i) != 37 { None } else { Some((d(s.at(i + 1))? * 16 + d(s.at(i + 2))?) as u8) }
    };
    let mut i = 0;
    while i < s.len() {
        if s.at(i) != 37 {
            out.push(s.at(i));
            i += 1;
            continue;
        }
        let bad = |vm: &mut Vm| Err(vm.error(P::URIError, "URI malformed"));
        let Some(b) = hex(i) else { return bad(vm) };
        let n = match b {
            0..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return bad(vm),
        };
        let mut bytes = vec![b];
        for k in 1..n {
            if i + k * 3 >= s.len() {
                return bad(vm);
            }
            match hex(i + k * 3) {
                Some(x) => bytes.push(x),
                None => return bad(vm),
            }
        }
        let Ok(t) = std::str::from_utf8(&bytes) else { return bad(vm) };
        if n == 1 && keep.contains(t) {
            out.extend(s.slice(i, i + 3).iter());
        } else {
            out.extend(t.encode_utf16());
        }
        i += n * 3;
    }
    Ok(vm.ustr(&out))
}

fn this_symbol(vm: &mut Vm, v: Value) -> Res {
    if v.is_sym() {
        return Ok(v);
    }
    match v.to_obj().filter(|o| o.class == Class::Symbol).and_then(|o| o.prim()) {
        Some(s) => Ok(s),
        None => vm.incompatible("Symbol.prototype.valueOf", v),
    }
}
fn this_bool(vm: &mut Vm, v: Value) -> Res {
    if v.is_bool() {
        return Ok(v);
    }
    match v.to_obj().filter(|o| o.class == Class::Boolean).and_then(|o| o.prim()) {
        Some(s) => Ok(s),
        None => vm.incompatible("Boolean.prototype.valueOf", v),
    }
}

/// `Object.prototype.toString`
pub fn object_text(vm: &mut Vm, this: Value, _: Args) -> Res {
    if this.is_undef() {
        return Ok(vm.str("[object Undefined]"));
    }
    if this.is_null() {
        return Ok(vm.str("[object Null]"));
    }
    let o = vm.to_object(this)?;
    let name = if vm.is_array(Value::obj(o))? {
        "Array"
    } else {
        match o.class {
            _ if o.has(CALLABLE) => "Function",
            Class::Error => "Error",
            Class::Boolean => "Boolean",
            Class::Number => "Number",
            Class::String => "String",
            Class::Date => "Date",
            Class::RegExp => "RegExp",
            Class::Arguments => "Arguments",
            _ => "Object",
        }
    };
    let t = vm.get(o, sym::TO_STRING_TAG)?;
    if t.is_str() {
        return Ok(vm.str(&format!("[object {}]", t.as_str())));
    }
    Ok(vm.str(&format!("[object {name}]")))
}

pub fn setup(vm: &mut Vm) {
    let r = vm.realm;
    let global = r.global;
    let op = r.proto(P::Object);
    let c = vm.constructor(P::Object, "Object", 1, |vm, _, args| {
        if vm.new_target.is_obj() && vm.new_target != vm.callee {
            return vm.object_for(vm.new_target, P::Object, Class::Object, Data::None).map(Value::obj);
        }
        let v = args.get(0);
        if v.is_nullish() { Ok(Value::obj(vm.object())) } else { vm.to_object(v).map(Value::obj) }
    });
    vm.methods_on(
        op,
        &[
            ("hasOwnProperty", 1, |vm, this, args| {
                let k = vm.to_key(args.get(0))?;
                let o = vm.to_object(this)?;
                vm.has_own(o, k).map(Value::bool)
            }),
            ("isPrototypeOf", 1, |vm, this, args| {
                let Some(mut v) = args.get(0).to_obj() else { return Ok(FALSE) };
                let o = vm.to_object(this)?;
                while let Some(p) = vm.get_proto(v)? {
                    if p == o {
                        return Ok(TRUE);
                    }
                    v = p;
                }
                Ok(FALSE)
            }),
            ("propertyIsEnumerable", 1, |vm, this, args| {
                let k = vm.to_key(args.get(0))?;
                let o = vm.to_object(this)?;
                Ok(Value::bool(vm.get_own(o, k)?.is_some_and(|d| d.flags & ENUMERABLE != 0)))
            }),
            ("valueOf", 0, |vm, this, _| vm.to_object(this).map(Value::obj)),
            ("toString", 0, object_text),
            ("toLocaleString", 0, |vm, this, _| vm.invoke_method(this, a::TO_STRING, &[])),
            ("__defineGetter__", 2, |vm, this, args| {
                let o = vm.to_object(this)?;
                if !args.get(1).is_callable() {
                    return vm.not_callable(args.get(1));
                }
                let k = vm.to_key(args.get(0))?;
                vm.define_or_throw(o, k, Desc { has: HAS_GET | HAS_ENUMERABLE | HAS_CONFIGURABLE, ..Desc::accessor(args.get(1), UNDEFINED, ENUMERABLE | CONFIGURABLE) })?;
                Ok(UNDEFINED)
            }),
            ("__defineSetter__", 2, |vm, this, args| {
                let o = vm.to_object(this)?;
                if !args.get(1).is_callable() {
                    return vm.not_callable(args.get(1));
                }
                let k = vm.to_key(args.get(0))?;
                vm.define_or_throw(o, k, Desc { has: HAS_SET | HAS_ENUMERABLE | HAS_CONFIGURABLE, ..Desc::accessor(UNDEFINED, args.get(1), ENUMERABLE | CONFIGURABLE) })?;
                Ok(UNDEFINED)
            }),
            ("__lookupGetter__", 1, |vm, this, args| lookup(vm, this, args, false)),
            ("__lookupSetter__", 1, |vm, this, args| lookup(vm, this, args, true)),
        ],
    );
    fn lookup(vm: &mut Vm, this: Value, args: Args, setter: bool) -> Res {
        let mut o = vm.to_object(this)?;
        let k = vm.to_key(args.get(0))?;
        loop {
            if let Some(d) = vm.get_own(o, k)? {
                return Ok(if !d.is_accessor() { UNDEFINED } else if setter { d.set } else { d.get });
            }
            match vm.get_proto(o)? {
                Some(p) => o = p,
                None => return Ok(UNDEFINED),
            }
        }
    }
    let g = vm.native("get __proto__", 0, |vm, this, _| {
        let o = vm.to_object(this)?;
        vm.get_proto(o).map(Value::or_null)
    });
    let s = vm.native("set __proto__", 1, |vm, this, args| {
        if this.is_nullish() {
            return vm.type_err("Object.prototype.__proto__ called on null or undefined");
        }
        let (Some(o), v) = (this.to_obj(), args.get(0)) else { return Ok(UNDEFINED) };
        if (v.is_obj() || v.is_null()) && !vm.set_proto(o, v.to_obj())? {
            return vm.type_err("Cyclic __proto__ value or object is not extensible");
        }
        Ok(UNDEFINED)
    });
    vm.put_accessor(op, a::PROTO, Some(Value::obj(g)), Some(Value::obj(s)), CONFIGURABLE);

    vm.methods_on(
        c,
        &[
            ("getPrototypeOf", 1, |vm, _, args| {
                let o = vm.to_object(args.get(0))?;
                vm.get_proto(o).map(Value::or_null)
            }),
            ("setPrototypeOf", 2, |vm, _, args| {
                let (o, p) = (args.get(0), args.get(1));
                if o.is_nullish() {
                    return vm.type_err("Object.setPrototypeOf called on null or undefined");
                }
                if !p.is_obj() && !p.is_null() {
                    let s = vm.show(p);
                    return vm.type_err(&format!("Object prototype may only be an Object or null: {s}"));
                }
                if let Some(t) = o.to_obj() {
                    if !vm.set_proto(t, p.to_obj())? {
                        return vm.type_err("Cyclic __proto__ value or object is not extensible");
                    }
                }
                Ok(o)
            }),
            ("create", 2, |vm, _, args| {
                let p = args.get(0);
                if !p.is_obj() && !p.is_null() {
                    let s = vm.show(p);
                    return vm.type_err(&format!("Object prototype may only be an Object or null: {s}"));
                }
                let o = vm.object_of(Class::Object, p.to_obj(), Data::None);
                if !args.get(1).is_undef() {
                    vm.define_all(o, args.get(1))?;
                }
                Ok(Value::obj(o))
            }),
            ("defineProperty", 3, |vm, _, args| {
                let Some(o) = args.get(0).to_obj() else { return vm.type_err("Object.defineProperty called on non-object") };
                let k = vm.to_key(args.get(1))?;
                let d = vm.to_desc(args.get(2))?;
                vm.define_or_throw(o, k, d)?;
                Ok(args.get(0))
            }),
            ("defineProperties", 2, |vm, _, args| {
                let Some(o) = args.get(0).to_obj() else { return vm.type_err("Object.defineProperties called on non-object") };
                vm.define_all(o, args.get(1))?;
                Ok(args.get(0))
            }),
            ("getOwnPropertyDescriptor", 2, |vm, _, args| {
                let o = vm.to_object(args.get(0))?;
                let k = vm.to_key(args.get(1))?;
                let d = vm.get_own(o, k)?;
                Ok(vm.from_desc(d))
            }),
            ("getOwnPropertyDescriptors", 1, |vm, _, args| {
                let o = vm.to_object(args.get(0))?;
                let out = vm.object();
                for k in vm.own_keys(o)? {
                    let d = vm.get_own(o, k)?;
                    let d = vm.from_desc(d);
                    if !d.is_undef() {
                        vm.create(out, k, d)?;
                    }
                }
                Ok(Value::obj(out))
            }),
            ("getOwnPropertyNames", 1, |vm, _, args| {
                let o = vm.to_object(args.get(0))?;
                let keys = vm.own_keys(o)?;
                let v = keys.into_iter().filter(|&k| !vm.core.is_symbol(k)).collect::<Vec<_>>();
                Ok(vm.key_array(&v))
            }),
            ("getOwnPropertySymbols", 1, |vm, _, args| {
                let o = vm.to_object(args.get(0))?;
                let keys = vm.own_keys(o)?;
                let v = keys.into_iter().filter(|&k| vm.core.is_symbol(k)).collect::<Vec<_>>();
                Ok(vm.key_array(&v))
            }),
            ("keys", 1, |vm, _, args| {
                let o = vm.to_object(args.get(0))?;
                let v = vm.listed(o, true, false)?;
                Ok(Value::obj(vm.array(v)))
            }),
            ("values", 1, |vm, _, args| {
                let o = vm.to_object(args.get(0))?;
                let v = vm.listed(o, false, true)?;
                Ok(Value::obj(vm.array(v)))
            }),
            ("entries", 1, |vm, _, args| {
                let o = vm.to_object(args.get(0))?;
                let v = vm.listed(o, true, true)?;
                Ok(Value::obj(vm.array(v)))
            }),
            ("assign", 2, |vm, _, args| {
                let to = vm.to_object(args.get(0))?;
                for &s in args.from(1) {
                    if s.is_nullish() {
                        continue;
                    }
                    let o = vm.to_object(s)?;
                    for k in vm.own_keys(o)? {
                        if vm.get_own(o, k)?.is_some_and(|d| d.flags & ENUMERABLE != 0) {
                            let v = vm.get(o, k)?;
                            vm.set_or_throw(to, k, v)?;
                        }
                    }
                }
                Ok(Value::obj(to))
            }),
            ("is", 2, |vm, _, args| Ok(Value::bool(vm.same_value(args.get(0), args.get(1))))),
            ("preventExtensions", 1, |vm, _, args| {
                if let Some(o) = args.get(0).to_obj() {
                    if !vm.prevent_extensions(o)? {
                        return vm.type_err("Cannot prevent extensions");
                    }
                }
                Ok(args.get(0))
            }),
            ("isExtensible", 1, |vm, _, args| match args.get(0).to_obj() {
                Some(o) => vm.is_extensible(o).map(Value::bool),
                None => Ok(FALSE),
            }),
            ("seal", 1, |vm, _, args| {
                if let Some(o) = args.get(0).to_obj() {
                    if !vm.harden(o, false)? {
                        return vm.type_err("Cannot seal");
                    }
                }
                Ok(args.get(0))
            }),
            ("freeze", 1, |vm, _, args| {
                if let Some(o) = args.get(0).to_obj() {
                    if o.class == Class::Typed && vm.typed_len(o).unwrap_or(0) > 0 {
                        return vm.type_err("Cannot freeze array buffer views with elements");
                    }
                    if !vm.harden(o, true)? {
                        return vm.type_err("Cannot freeze");
                    }
                }
                Ok(args.get(0))
            }),
            ("isSealed", 1, |vm, _, args| hardened(vm, args.get(0), CONFIGURABLE)),
            ("isFrozen", 1, |vm, _, args| hardened(vm, args.get(0), CONFIGURABLE | WRITABLE)),
            ("fromEntries", 1, |vm, _, args| {
                if args.get(0).is_nullish() {
                    return vm.type_err("undefined is not iterable");
                }
                let out = vm.object();
                vm.iterate(args.get(0), |vm, e| {
                    let Some(e) = e.to_obj() else {
                        let s = vm.show(e);
                        return vm.type_err(&format!("Iterator value {s} is not an entry object"));
                    };
                    let k = vm.get(e, Key::index(0))?;
                    let v = vm.get(e, Key::index(1))?;
                    let k = vm.to_key(k)?;
                    vm.create(out, k, v)?;
                    Ok(())
                })?;
                Ok(Value::obj(out))
            }),
            ("hasOwn", 2, |vm, _, args| {
                let o = vm.to_object(args.get(0))?;
                let k = vm.to_key(args.get(1))?;
                vm.has_own(o, k).map(Value::bool)
            }),
            ("groupBy", 2, |vm, _, args| {
                let g = vm.group(args.get(0), args.get(1), false)?;
                let out = vm.object_of(Class::Object, None, Data::None);
                for (k, v) in g {
                    let k = vm.to_key(k)?;
                    vm.create(out, k, Value::obj(v))?;
                }
                Ok(Value::obj(out))
            }),
        ],
    );
    fn hardened(vm: &mut Vm, v: Value, no: u8) -> Res {
        let Some(o) = v.to_obj() else { return Ok(TRUE) };
        if vm.is_extensible(o)? {
            return Ok(FALSE);
        }
        for k in vm.own_keys(o)? {
            if let Some(d) = vm.get_own(o, k)? {
                let f = if d.is_accessor() { no & !WRITABLE } else { no };
                if d.flags & f != 0 {
                    return Ok(FALSE);
                }
            }
        }
        Ok(TRUE)
    }

    // Function.
    let fp = r.proto(P::Function);
    let fc = vm.constructor(P::Function, "Function", 1, |vm, _, args| vm.function_from(args, false, false));
    let _ = fc;
    vm.methods_on(
        fp,
        &[
            ("apply", 2, |vm, this, args| {
                if !this.is_callable() {
                    return vm.type_err("Function.prototype.apply was called on a value that is not a function");
                }
                let list = if args.get(1).is_nullish() { Vec::new() } else { vm.array_like(args.get(1))? };
                vm.call(this, args.get(0), &list)
            }),
            ("bind", 1, |vm, this, args| {
                let Some(t) = this.to_obj().filter(|t| t.has(CALLABLE)) else { return vm.type_err("Bind must be called on a function") };
                let proto = vm.get_proto(t)?;
                let mut o = vm.object_of(Class::Function, proto, Data::Bound(Box::new(Bound { target: t, this: args.get(0), args: args.from(1).to_vec() })));
                o.flags |= CALLABLE | t.flags & CONSTRUCTOR;
                let mut len = 0.0;
                if vm.has_own(t, a::LENGTH)? {
                    let n = vm.get(t, a::LENGTH)?;
                    if n.is_num() {
                        len = (vm.to_int(n)? - args.n.saturating_sub(1) as f64).max(0.0);
                    }
                }
                vm.put(o, a::LENGTH, Value::num(len), CONFIGURABLE);
                let n = vm.get(t, a::NAME)?;
                let n = if n.is_str() { n.as_str().to_string() } else { String::new() };
                let n = vm.str(&format!("bound {n}"));
                vm.put(o, a::NAME, n, CONFIGURABLE);
                Ok(Value::obj(o))
            }),
            ("call", 1, |vm, this, args| vm.call(this, args.get(0), args.from(1))),
            ("toString", 0, |vm, this, _| vm.function_text(this)),
        ],
    );
    let h = vm.symbol_method(fp, sym::HAS_INSTANCE, "[Symbol.hasInstance]", 1, |vm, this, args| vm.has_instance(this, args.get(0)).map(Value::bool), 0);
    let mut r = r;
    r.has_instance = h;
    r.fn_apply = vm.get_name(fp, "apply").unwrap_or(UNDEFINED);
    r.fn_call = vm.get_name(fp, "call").unwrap_or(UNDEFINED);
    let t = vm.native("", 0, |vm, _, _| vm.type_err("'caller', 'callee', and 'arguments' properties may not be accessed on strict mode functions or the arguments objects for calls to them"));
    vm.put(t, a::LENGTH, Value::int(0), 0);
    let e = Value::str(vm.empty);
    vm.put(t, a::NAME, e, 0);
    let _ = vm.prevent_extensions(t);
    r.thrower = Value::obj(t);
    for k in [a::CALLER, a::ARGUMENTS] {
        vm.put_accessor(fp, k, Some(r.thrower), Some(r.thrower), CONFIGURABLE);
    }

    // Errors.
    let ep = vm.proto_object(P::Error, P::Object);
    let ec = vm.constructor(P::Error, "Error", 1, |vm, _, args| error_ctor(vm, args, P::Error));
    vm.put_name(ec, "stackTraceLimit", Value::int(10), ALL);
    vm.method_on(ec, "captureStackTrace", 2, |vm, _, args| {
        let Some(o) = args.get(0).to_obj() else { return vm.type_err("Invalid object passed to captureStackTrace") };
        let m = vm.get(o, a::MESSAGE)?;
        let m = if m.is_undef() { None } else { Some(vm.to_text(m)?) };
        vm.capture_stack(o, m.as_deref());
        Ok(UNDEFINED)
    });
    vm.method_on(ec, "isError", 1, |_, _, args| Ok(Value::bool(args.get(0).to_obj().is_some_and(|o| o.class == Class::Error))));
    vm.method_on(ep, "toString", 0, |vm, this, _| {
        let Some(o) = this.to_obj() else { return vm.incompatible("Error.prototype.toString", this) };
        let n = vm.get(o, a::NAME)?;
        let n = if n.is_undef() { "Error".into() } else { vm.to_text(n)? };
        let m = vm.get(o, a::MESSAGE)?;
        let m = if m.is_undef() { String::new() } else { vm.to_text(m)? };
        Ok(vm.str(&if n.is_empty() { m } else if m.is_empty() { n } else { format!("{n}: {m}") }))
    });
    macro_rules! error {
        ($($p:ident $n:literal $len:literal),*) => {$(
            let p = vm.proto_object(P::$p, P::Error);
            let c = vm.constructor(P::$p, $n, $len, |vm, _, args| error_ctor(vm, args, P::$p));
            let _ = vm.set_proto(c, Some(ec));
            for (k, t) in [(a::NAME, $n), (a::MESSAGE, "")] {
                let t = vm.str(t);
                vm.put(p, k, t, HIDDEN);
            }
        )*};
    }
    for (k, t) in [(a::NAME, "Error"), (a::MESSAGE, "")] {
        let t = vm.str(t);
        vm.put(ep, k, t, HIDDEN);
    }
    error!(TypeError "TypeError" 1, RangeError "RangeError" 1, SyntaxError "SyntaxError" 1, ReferenceError "ReferenceError" 1, EvalError "EvalError" 1, URIError "URIError" 1, AggregateError "AggregateError" 2);

    // Boolean.
    let up = r.proto(P::Object);
    let bp = vm.object_of(Class::Boolean, Some(up), Data::Prim(FALSE));
    r.set_proto(P::Boolean, bp);
    vm.constructor(P::Boolean, "Boolean", 1, |vm, _, args| {
        let b = Value::bool(vm.truthy(args.get(0)));
        if vm.new_target.is_undef() {
            return Ok(b);
        }
        vm.object_for(vm.new_target, P::Boolean, Class::Boolean, Data::Prim(b)).map(Value::obj)
    });
    vm.methods_on(
        bp,
        &[
            ("toString", 0, |vm, this, _| {
                let b = this_bool(vm, this)?;
                vm.to_str(b).map(Value::str)
            }),
            ("valueOf", 0, |vm, this, _| this_bool(vm, this)),
        ],
    );

    // Symbol.
    let sp = vm.proto_object(P::Symbol, P::Object);
    let sc = vm.constructor(P::Symbol, "Symbol", 0, |vm, _, args| {
        if !vm.new_target.is_undef() {
            return vm.type_err("Symbol is not a constructor");
        }
        let about = if args.get(0).is_undef() { UNDEFINED } else { Value::str(vm.to_str(args.get(0))?) };
        Ok(Value::sym(vm.core.symbol(about, false)))
    });
    for (i, n) in SYMBOLS.iter().enumerate() {
        let v = vm.core.atoms.list[sym::ITERATOR.0 as usize + i];
        vm.put_name(sc, n, v, 0);
    }
    vm.methods_on(
        sc,
        &[
            ("for", 1, |vm, _, args| {
                let s = vm.to_str(args.get(0))?;
                let k = vm.core.key_of(s);
                if let Some(&v) = vm.symbols.get(&k) {
                    return Ok(v);
                }
                let v = Value::sym(vm.core.symbol(Value::str(s), false));
                vm.symbols.insert(k, v);
                Ok(v)
            }),
            ("keyFor", 1, |vm, _, args| {
                if !args.get(0).is_sym() {
                    let s = vm.show(args.get(0));
                    return vm.type_err(&format!("{s} is not a symbol"));
                }
                let k = vm.symbols.iter().find(|x| *x.1 == args.get(0)).map(|x| x.1.as_sym().about);
                Ok(k.unwrap_or(UNDEFINED))
            }),
        ],
    );
    vm.methods_on(
        sp,
        &[
            ("toString", 0, |vm, this, _| {
                let s = this_symbol(vm, this)?;
                let t = vm.core.text_of(s.as_sym().key);
                Ok(vm.str(&t))
            }),
            ("valueOf", 0, |vm, this, _| this_symbol(vm, this)),
        ],
    );
    let d = vm.core.intern_str("description");
    vm.getter_on(sp, d, |vm, this, _| Ok(this_symbol(vm, this)?.as_sym().about));
    vm.symbol_method(sp, sym::TO_PRIMITIVE, "[Symbol.toPrimitive]", 1, |vm, this, _| this_symbol(vm, this), CONFIGURABLE);
    vm.tag(sp, "Symbol");

    // Global functions and values.
    let g = Value::obj(global);
    vm.put_name(global, "globalThis", g, HIDDEN);
    vm.put(global, a::UNDEFINED, UNDEFINED, 0);
    vm.put(global, a::NAN, Value::double(f64::NAN), 0);
    vm.put(global, a::INFINITY, Value::double(f64::INFINITY), 0);
    r.eval = vm.method_on(global, "eval", 1, |vm, _, args| vm.indirect_eval(args.get(0)));
    vm.methods_on(
        global,
        &[
            ("encodeURIComponent", 1, |vm, _, args| uri_encode(vm, args.get(0), "-_.!~*'()")),
            ("encodeURI", 1, |vm, _, args| uri_encode(vm, args.get(0), "-_.!~*'();/?:@&=+$,#")),
            ("decodeURIComponent", 1, |vm, _, args| uri_decode(vm, args.get(0), "")),
            ("decodeURI", 1, |vm, _, args| uri_decode(vm, args.get(0), ";/?:@&=+$,#")),
            ("escape", 1, |vm, _, args| {
                let s = vm.to_str(args.get(0))?;
                let mut out = String::new();
                for c in s.chars().iter() {
                    match char::from_u32(c as u32) {
                        Some(x) if x.is_ascii_alphanumeric() || "@*_+-./".contains(x) => out.push(x),
                        _ if c < 256 => out.push_str(&format!("%{c:02X}")),
                        _ => out.push_str(&format!("%u{c:04X}")),
                    }
                }
                Ok(vm.str(&out))
            }),
            ("unescape", 1, |vm, _, args| {
                let s = vm.to_str(args.get(0))?.chars();
                let hex = |a: usize, n: usize| -> Option<u16> {
                    if a + n > s.len() {
                        return None;
                    }
                    s.slice(a, a + n).iter().try_fold(0u16, |v, c| Some(v * 16 + char::from_u32(c as u32)?.to_digit(16)? as u16))
                };
                let mut out = Vec::new();
                let mut i = 0;
                while i < s.len() {
                    let mut c = s.at(i);
                    i += 1;
                    if c == 37 {
                        if i < s.len() && s.at(i) == 117 {
                            if let Some(v) = hex(i + 1, 4) {
                                c = v;
                                i += 5;
                            }
                        } else if let Some(v) = hex(i, 2) {
                            c = v;
                            i += 2;
                        }
                    }
                    out.push(c);
                }
                Ok(vm.ustr(&out))
            }),
        ],
    );
}

impl Vm {
    pub fn key_array(&mut self, keys: &[Key]) -> Value {
        let mut l = crate::heap::List::new();
        for &k in keys {
            let v = self.key_value(k);
            l.push(v);
        }
        Value::obj(self.array(std::mem::take(&mut *l)))
    }
}
