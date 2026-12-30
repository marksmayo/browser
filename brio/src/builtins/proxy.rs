//! Proxy and Reflect.

use crate::atoms::*;
use crate::object::*;
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;

impl Vm {
    /// Target, handler and the trap, if there is one.
    fn trap(&mut self, o: Gc<Obj>, k: Key) -> Res<(Gc<Obj>, Value, Option<Value>)> {
        self.deeper()?;
        let (t, h) = *o.proxy().unwrap();
        let Some(t) = t.to_obj() else {
            let n = self.core.text_of(k);
            return self.type_err(&format!("Cannot perform '{n}' on a proxy that has been revoked"));
        };
        let f = self.method(h, k)?;
        Ok((t, h, f))
    }
    fn lied<T>(&mut self, trap: Key, k: Key, why: &str) -> Res<T> {
        let (t, n) = (self.core.text_of(trap), if k == Key::NONE { String::new() } else { format!(" for property '{}'", self.core.text_of(k)) });
        self.type_err(&format!("'{t}' on proxy: trap result{n} {why}"))
    }

    pub fn proxy_get(&mut self, o: Gc<Obj>, k: Key, this: Value) -> Res {
        let (t, h, f) = self.trap(o, a::GET)?;
        let Some(f) = f else { return self.get_from(t, k, this) };
        let name = self.key_value(k);
        let v = self.call(f, h, &[Value::obj(t), name, this])?;
        if let Some(d) = self.get_own(t, k)?.filter(|d| d.flags & CONFIGURABLE == 0) {
            if (d.is_accessor() && d.get.is_undef() && !v.is_undef()) || (!d.is_accessor() && d.flags & WRITABLE == 0 && !self.same_value(v, d.value)) {
                return self.lied(a::GET, k, "differs from the property of the target, which cannot change");
            }
        }
        Ok(v)
    }
    pub fn proxy_set(&mut self, o: Gc<Obj>, k: Key, v: Value, this: Value) -> Res<bool> {
        let (t, h, f) = self.trap(o, a::SET)?;
        let Some(f) = f else { return self.set_from(t, k, v, this) };
        let name = self.key_value(k);
        let r = self.call(f, h, &[Value::obj(t), name, v, this])?;
        if !self.truthy(r) {
            return Ok(false);
        }
        if let Some(d) = self.get_own(t, k)?.filter(|d| d.flags & CONFIGURABLE == 0) {
            if (d.is_accessor() && d.set.is_undef()) || (!d.is_accessor() && d.flags & WRITABLE == 0 && !self.same_value(v, d.value)) {
                return self.lied(a::SET, k, "is truish for a property that cannot change");
            }
        }
        Ok(true)
    }
    pub fn proxy_has(&mut self, o: Gc<Obj>, k: Key) -> Res<bool> {
        let (t, h, f) = self.trap(o, a::HAS)?;
        let Some(f) = f else { return self.has(t, k) };
        let name = self.key_value(k);
        let r = self.call(f, h, &[Value::obj(t), name])?;
        let yes = self.truthy(r);
        if !yes {
            if let Some(d) = self.get_own(t, k)? {
                if d.flags & CONFIGURABLE == 0 || !self.is_extensible(t)? {
                    return self.lied(a::HAS, k, "is falsish for a property that the target must have");
                }
            }
        }
        Ok(yes)
    }
    pub fn proxy_delete(&mut self, o: Gc<Obj>, k: Key) -> Res<bool> {
        let (t, h, f) = self.trap(o, a::DELETE_PROPERTY)?;
        let Some(f) = f else { return self.delete(t, k) };
        let name = self.key_value(k);
        let r = self.call(f, h, &[Value::obj(t), name])?;
        if !self.truthy(r) {
            return Ok(false);
        }
        if let Some(d) = self.get_own(t, k)? {
            if d.flags & CONFIGURABLE == 0 || !self.is_extensible(t)? {
                return self.lied(a::DELETE_PROPERTY, k, "is truish for a property that cannot go");
            }
        }
        Ok(true)
    }
    /// May an object have such a property, given what is there?
    fn compatible(&mut self, extensible: bool, d: &Desc, old: Option<Desc>) -> bool {
        let Some(o) = old else { return extensible };
        if o.flags & CONFIGURABLE != 0 {
            return true;
        }
        if d.has & HAS_CONFIGURABLE != 0 && d.flags & CONFIGURABLE != 0 {
            return false;
        }
        if d.has & HAS_ENUMERABLE != 0 && (d.flags ^ o.flags) & ENUMERABLE != 0 {
            return false;
        }
        if !d.is_accessor() && !d.is_data() {
            return true;
        }
        if d.is_accessor() != o.is_accessor() {
            return false;
        }
        if d.is_accessor() {
            return (d.has & HAS_GET == 0 || self.same_value(d.get, o.get)) && (d.has & HAS_SET == 0 || self.same_value(d.set, o.set));
        }
        o.flags & WRITABLE != 0 || !(d.has & HAS_WRITABLE != 0 && d.flags & WRITABLE != 0) && (d.has & HAS_VALUE == 0 || self.same_value(d.value, o.value))
    }
    pub fn proxy_get_own(&mut self, o: Gc<Obj>, k: Key) -> Res<Option<Desc>> {
        const T: Key = a::GET_OWN_PROPERTY_DESCRIPTOR;
        let (t, h, f) = self.trap(o, T)?;
        let Some(f) = f else { return self.get_own(t, k) };
        let name = self.key_value(k);
        let r = self.call(f, h, &[Value::obj(t), name])?;
        if !r.is_obj() && !r.is_undef() {
            return self.lied(T, k, "is neither object nor undefined");
        }
        let old = self.get_own(t, k)?;
        if r.is_undef() {
            if let Some(d) = old {
                if d.flags & CONFIGURABLE == 0 || !self.is_extensible(t)? {
                    return self.lied(T, k, "is undefined for a property that the target must have");
                }
            }
            return Ok(None);
        }
        let ext = self.is_extensible(t)?;
        let mut d = self.to_desc(r)?;
        if d.is_accessor() {
            d.has |= HAS_GET | HAS_SET;
            d.flags |= ACCESSOR;
        } else {
            d.has |= HAS_VALUE | HAS_WRITABLE;
        }
        d.has |= HAS_ENUMERABLE | HAS_CONFIGURABLE;
        if !self.compatible(ext, &d, old) {
            return self.lied(T, k, "is not compatible with the property of the target");
        }
        if d.flags & CONFIGURABLE == 0 && old.is_none_or(|o| o.flags & CONFIGURABLE != 0 || (!d.is_accessor() && d.flags & WRITABLE == 0 && o.flags & WRITABLE != 0)) {
            return self.lied(T, k, "says that the property cannot change, but in the target it can");
        }
        Ok(Some(d))
    }
    pub fn proxy_define(&mut self, o: Gc<Obj>, k: Key, d: Desc) -> Res<bool> {
        let (t, h, f) = self.trap(o, a::DEFINE_PROPERTY)?;
        let Some(f) = f else { return self.define(t, k, d) };
        let name = self.key_value(k);
        let desc = self.from_desc(Some(d));
        let r = self.call(f, h, &[Value::obj(t), name, desc])?;
        if !self.truthy(r) {
            return Ok(false);
        }
        let old = self.get_own(t, k)?;
        let ext = self.is_extensible(t)?;
        let fixed = d.has & HAS_CONFIGURABLE != 0 && d.flags & CONFIGURABLE == 0;
        let bad = match old {
            None => !ext || fixed,
            Some(o) => {
                !self.compatible(ext, &d, old)
                    || (fixed && o.flags & CONFIGURABLE != 0)
                    || (!o.is_accessor() && o.flags & (CONFIGURABLE | WRITABLE) == WRITABLE && d.has & HAS_WRITABLE != 0 && d.flags & WRITABLE == 0)
            }
        };
        if bad {
            return self.lied(a::DEFINE_PROPERTY, k, "is truish for something that the target does not allow");
        }
        Ok(true)
    }
    pub fn proxy_get_proto(&mut self, o: Gc<Obj>) -> Res<Option<Gc<Obj>>> {
        let (t, h, f) = self.trap(o, a::GET_PROTOTYPE_OF)?;
        let Some(f) = f else { return self.get_proto(t) };
        let r = self.call(f, h, &[Value::obj(t)])?;
        if !r.is_obj() && !r.is_null() {
            return self.lied(a::GET_PROTOTYPE_OF, Key::NONE, "is neither object nor null");
        }
        if !self.is_extensible(t)? && self.get_proto(t)? != r.to_obj() {
            return self.lied(a::GET_PROTOTYPE_OF, Key::NONE, "is not the prototype of a target that cannot change");
        }
        Ok(r.to_obj())
    }
    pub fn proxy_set_proto(&mut self, o: Gc<Obj>, p: Option<Gc<Obj>>) -> Res<bool> {
        let (t, h, f) = self.trap(o, a::SET_PROTOTYPE_OF)?;
        let Some(f) = f else { return self.set_proto(t, p) };
        let r = self.call(f, h, &[Value::obj(t), Value::or_null(p)])?;
        if !self.truthy(r) {
            return Ok(false);
        }
        if !self.is_extensible(t)? && self.get_proto(t)? != p {
            return self.lied(a::SET_PROTOTYPE_OF, Key::NONE, "is truish for a target that cannot change");
        }
        Ok(true)
    }
    pub fn proxy_is_extensible(&mut self, o: Gc<Obj>) -> Res<bool> {
        let (t, h, f) = self.trap(o, a::IS_EXTENSIBLE)?;
        let Some(f) = f else { return self.is_extensible(t) };
        let r = self.call(f, h, &[Value::obj(t)])?;
        let yes = self.truthy(r);
        if yes != self.is_extensible(t)? {
            return self.lied(a::IS_EXTENSIBLE, Key::NONE, "does not reflect extensibility of the target");
        }
        Ok(yes)
    }
    pub fn proxy_prevent_extensions(&mut self, o: Gc<Obj>) -> Res<bool> {
        let (t, h, f) = self.trap(o, a::PREVENT_EXTENSIONS)?;
        let Some(f) = f else { return self.prevent_extensions(t) };
        let r = self.call(f, h, &[Value::obj(t)])?;
        let yes = self.truthy(r);
        if yes && self.is_extensible(t)? {
            return self.lied(a::PREVENT_EXTENSIONS, Key::NONE, "is truish but the target is extensible");
        }
        Ok(yes)
    }
    pub fn proxy_own_keys(&mut self, o: Gc<Obj>) -> Res<Vec<Key>> {
        let (t, h, f) = self.trap(o, a::OWN_KEYS)?;
        let Some(f) = f else { return self.own_keys(t) };
        let r = self.call(f, h, &[Value::obj(t)])?;
        let mut out: Vec<Key> = Vec::new();
        for v in self.array_like(r)? {
            if !v.is_str() && !v.is_sym() {
                let s = self.show(v);
                return self.type_err(&format!("{s} is not a valid property name"));
            }
            let k = self.to_key(v)?;
            if out.contains(&k) {
                return self.lied(a::OWN_KEYS, k, "has an entry twice");
            }
            out.push(k);
        }
        let ext = self.is_extensible(t)?;
        let mut n = 0;
        for k in self.own_keys(t)? {
            let there = out.contains(&k);
            n += there as usize;
            if !there && (!ext || self.get_own(t, k)?.is_some_and(|d| d.flags & CONFIGURABLE == 0)) {
                return self.lied(a::OWN_KEYS, k, "does not include it");
            }
        }
        if !ext && n != out.len() {
            return self.lied(a::OWN_KEYS, Key::NONE, "has extra keys but the target is not extensible");
        }
        Ok(out)
    }
    pub fn proxy_call(&mut self, o: Gc<Obj>, this: Value, args: Args, new_target: Value) -> Res {
        let make = !new_target.is_undef();
        let (t, h, f) = self.trap(o, if make { a::CONSTRUCT } else { a::APPLY })?;
        let t = Value::obj(t);
        let Some(f) = f else {
            if make {
                let nt = if new_target == Value::obj(o) { t } else { new_target };
                let _ = nt;
                return self.construct(t, args.all(), new_target);
            }
            return self.call(t, this, args.all());
        };
        let list = Value::obj(self.array(args.all().to_vec()));
        if !make {
            return self.call(f, h, &[t, this, list]);
        }
        let r = self.call(f, h, &[t, list, new_target])?;
        if !r.is_obj() { self.type_err("proxy [[Construct]] must return an object") } else { Ok(r) }
    }

    fn new_proxy(&mut self, args: Args) -> Res<Gc<Obj>> {
        let (Some(t), Some(_)) = (args.get(0).to_obj(), args.get(1).to_obj()) else {
            return self.type_err("Cannot create proxy with a non-object as target or handler");
        };
        let mut p = self.object_of(Class::Proxy, None, Data::Proxy(Box::new((args.get(0), args.get(1)))));
        p.flags |= EXOTIC | t.flags & (CALLABLE | CONSTRUCTOR);
        Ok(p)
    }
}

fn target(vm: &mut Vm, args: Args, name: &str) -> Res<Gc<Obj>> {
    match args.get(0).to_obj() {
        Some(o) => Ok(o),
        None => vm.type_err(&format!("Reflect.{name} called on non-object")),
    }
}

pub fn setup(vm: &mut Vm) {
    let r = vm.realm;
    let n = vm.str("Proxy");
    let c = vm.native_with(
        n,
        2,
        |vm, _, args| {
            vm.need_new("Proxy")?;
            vm.new_proxy(args).map(Value::obj)
        },
        None,
        true,
    );
    vm.put_name(r.global, "Proxy", Value::obj(c), HIDDEN);
    vm.method_on(c, "revocable", 2, |vm, _, args| {
        let p = Value::obj(vm.new_proxy(args)?);
        let f = vm.native_data(
            "",
            0,
            |vm, _, _| {
                if let Some(p) = vm.data(0).to_obj() {
                    *p.proxy().unwrap() = (NULL, NULL);
                    vm.set_data(0, NULL);
                }
                Ok(UNDEFINED)
            },
            &[p],
        );
        let o = vm.object();
        vm.put(o, a::PROXY, p, ALL);
        vm.put(o, a::REVOKE, f, ALL);
        Ok(Value::obj(o))
    });

    let m = vm.object();
    vm.put_name(r.global, "Reflect", Value::obj(m), HIDDEN);
    vm.tag(m, "Reflect");
    let _ = P::Object;
    vm.methods_on(
        m,
        &[
            ("apply", 3, |vm, _, args| {
                if !args.get(0).is_callable() {
                    return vm.not_callable(args.get(0));
                }
                let l = vm.array_like(args.get(2))?;
                vm.call(args.get(0), args.get(1), &l)
            }),
            ("construct", 2, |vm, _, args| {
                let f = args.get(0);
                let nt = if args.n > 2 { args.get(2) } else { f };
                for c in [f, nt] {
                    if !c.is_ctor() {
                        let s = vm.show(c);
                        return vm.type_err(&format!("{s} is not a constructor"));
                    }
                }
                let l = vm.array_like(args.get(1))?;
                vm.construct(f, &l, nt)
            }),
            ("defineProperty", 3, |vm, _, args| {
                let o = target(vm, args, "defineProperty")?;
                let k = vm.to_key(args.get(1))?;
                let d = vm.to_desc(args.get(2))?;
                vm.define(o, k, d).map(Value::bool)
            }),
            ("deleteProperty", 2, |vm, _, args| {
                let o = target(vm, args, "deleteProperty")?;
                let k = vm.to_key(args.get(1))?;
                vm.delete(o, k).map(Value::bool)
            }),
            ("get", 2, |vm, _, args| {
                let o = target(vm, args, "get")?;
                let k = vm.to_key(args.get(1))?;
                vm.get_from(o, k, if args.n > 2 { args.get(2) } else { args.get(0) })
            }),
            ("getOwnPropertyDescriptor", 2, |vm, _, args| {
                let o = target(vm, args, "getOwnPropertyDescriptor")?;
                let k = vm.to_key(args.get(1))?;
                let d = vm.get_own(o, k)?;
                Ok(vm.from_desc(d))
            }),
            ("getPrototypeOf", 1, |vm, _, args| {
                let o = target(vm, args, "getPrototypeOf")?;
                vm.get_proto(o).map(Value::or_null)
            }),
            ("has", 2, |vm, _, args| {
                let o = target(vm, args, "has")?;
                let k = vm.to_key(args.get(1))?;
                vm.has(o, k).map(Value::bool)
            }),
            ("isExtensible", 1, |vm, _, args| {
                let o = target(vm, args, "isExtensible")?;
                vm.is_extensible(o).map(Value::bool)
            }),
            ("ownKeys", 1, |vm, _, args| {
                let o = target(vm, args, "ownKeys")?;
                let k = vm.own_keys(o)?;
                Ok(vm.key_array(&k))
            }),
            ("preventExtensions", 1, |vm, _, args| {
                let o = target(vm, args, "preventExtensions")?;
                vm.prevent_extensions(o).map(Value::bool)
            }),
            ("set", 3, |vm, _, args| {
                let o = target(vm, args, "set")?;
                let k = vm.to_key(args.get(1))?;
                vm.set_from(o, k, args.get(2), if args.n > 3 { args.get(3) } else { args.get(0) }).map(Value::bool)
            }),
            ("setPrototypeOf", 2, |vm, _, args| {
                let o = target(vm, args, "setPrototypeOf")?;
                let p = args.get(1);
                if !p.is_obj() && !p.is_null() {
                    return vm.type_err("Object prototype may only be an Object or null");
                }
                vm.set_proto(o, p.to_obj()).map(Value::bool)
            }),
        ],
    );
}
