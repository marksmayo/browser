//! Map, Set, WeakMap, WeakSet, WeakRef and FinalizationRegistry.

use crate::atoms::*;
use crate::builtins::iterator::IterData;
use crate::heap::{Heap, List};
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;

/// A table that keeps its order. Entries that were removed leave a gap until there are too many;
/// the number of each lets iterators find their place again.
#[derive(Default)]
pub struct MapData {
    entries: Vec<(Value, Value, usize)>,
    index: Vec<u32>,
    pub size: usize,
    next: usize,
}

const GONE: u32 = u32::MAX;

fn hash(k: Value) -> usize {
    let h = if k.is_num() {
        let x = k.as_num();
        if x as i32 as f64 == x { x as i32 as u64 } else { x.to_bits() }
    } else if k.is_str() {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for c in k.as_str().chars().iter() {
            h = (h ^ c as u64).wrapping_mul(0x100_0000_01b3);
        }
        h
    } else if k.is_big() {
        k.as_big().n.to_f64().to_bits()
    } else {
        k.0 >> 4
    };
    let h = h.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (h ^ (h >> 32)) as usize
}

impl MapData {
    pub fn trace(&self, h: &mut Heap) {
        for e in &self.entries {
            h.mark(e.0);
            h.mark(e.1);
        }
    }
    fn find(&self, vm: &Vm, k: Value) -> Option<(usize, usize)> {
        if self.index.is_empty() {
            return None;
        }
        let m = self.index.len() - 1;
        let mut i = hash(k) & m;
        loop {
            match self.index[i] {
                0 => return None,
                GONE => {}
                n => {
                    let e = self.entries[n as usize - 1].0;
                    if e == k || vm.same_value_zero(e, k) {
                        return Some((i, n as usize - 1));
                    }
                }
            }
            i = (i + 1) & m;
        }
    }
    pub fn get(&self, vm: &Vm, k: Value) -> Option<Value> {
        self.find(vm, k).map(|f| self.entries[f.1].1)
    }
    pub fn has(&self, vm: &Vm, k: Value) -> bool {
        self.find(vm, k).is_some()
    }
    pub fn set(&mut self, vm: &mut Vm, k: Value, v: Value) {
        if let Some((_, e)) = self.find(vm, k) {
            self.entries[e].1 = v;
            return;
        }
        // Minus zero is zero.
        let k = if k.is_num() && k.as_num() == 0.0 { Value::int(0) } else { k };
        if (self.entries.len() + 1) * 2 > self.index.len() {
            self.rebuild();
        }
        vm.core.heap.since += 40;
        self.entries.push((k, v, self.next));
        self.next += 1;
        self.size += 1;
        self.enter(self.entries.len() as u32);
    }
    fn enter(&mut self, n: u32) {
        let m = self.index.len() - 1;
        let mut i = hash(self.entries[n as usize - 1].0) & m;
        while self.index[i] != 0 && self.index[i] != GONE {
            i = (i + 1) & m;
        }
        self.index[i] = n;
    }
    fn rebuild(&mut self) {
        self.entries.retain(|e| !e.0.is_empty());
        self.index = vec![0; ((self.entries.len() + 1) * 4).next_power_of_two().max(8)];
        for n in 1..=self.entries.len() {
            self.enter(n as u32);
        }
    }
    pub fn delete(&mut self, vm: &Vm, k: Value) -> bool {
        let Some((i, e)) = self.find(vm, k) else { return false };
        self.index[i] = GONE;
        self.entries[e].0 = EMPTY;
        self.entries[e].1 = UNDEFINED;
        self.size -= 1;
        true
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
        self.size = 0;
    }
    /// The next entry from a number on, and the number after it.
    pub fn after(&self, at: usize) -> Option<(Value, Value, usize)> {
        let mut i = if self.next == self.entries.len() { at } else { self.entries.partition_point(|e| e.2 < at) };
        while i < self.entries.len() {
            let e = self.entries[i];
            if !e.0.is_empty() {
                return Some((e.0, e.1, e.2 + 1));
            }
            i += 1;
        }
        None
    }
}

/// Things that do not keep what they are about alive.
pub enum WeakData {
    Map(QuickMap<u64, (Value, Value)>),
    Ref(Value),
    /// The callback, and what is watched: target, held value, token.
    Registry(Value, Vec<(Value, Value, Value)>),
}

impl WeakData {
    /// Mark what is held only while something else lives. Was there anything new?
    pub fn trace(&mut self, h: &mut Heap) -> bool {
        let mut more = false;
        let mut mark = |h: &mut Heap, v: Value| {
            more |= !Heap::is_marked(v);
            h.mark(v);
        };
        match self {
            WeakData::Map(m) => {
                for &(k, v) in m.values() {
                    if Heap::is_marked(k) {
                        mark(h, v);
                    }
                }
            }
            WeakData::Ref(_) => {}
            WeakData::Registry(f, cells) => {
                mark(h, *f);
                cells.iter().for_each(|c| mark(h, c.1));
            }
        }
        more
    }
    pub fn clear_dead(&mut self, due: &mut Vec<(Value, Value)>) {
        match self {
            WeakData::Map(m) => m.retain(|_, e| Heap::is_marked(e.0)),
            WeakData::Ref(v) => {
                if !Heap::is_marked(*v) {
                    *v = UNDEFINED;
                }
            }
            WeakData::Registry(f, cells) => cells.retain_mut(|c| {
                if !Heap::is_marked(c.2) {
                    c.2 = UNDEFINED;
                }
                let lives = Heap::is_marked(c.0);
                if !lives {
                    due.push((*f, c.1));
                }
                lives
            }),
        }
    }
}

fn data(vm: &mut Vm, v: Value, class: Class, name: &str) -> Res<&'static mut MapData> {
    match v.to_obj().filter(|o| o.class == class).and_then(|o| o.map()) {
        Some(m) => Ok(m),
        None => vm.incompatible(name, v),
    }
}
fn weak(vm: &mut Vm, v: Value, class: Class, name: &str) -> Res<&'static mut QuickMap<u64, (Value, Value)>> {
    match v.to_obj().filter(|o| o.class == class).and_then(|o| o.weak()) {
        Some(WeakData::Map(m)) => Ok(m),
        _ => vm.incompatible(name, v),
    }
}
/// Objects can be held weakly, and symbols that nobody can make again.
fn holdable(vm: &Vm, v: Value) -> bool {
    v.is_obj() || (v.is_sym() && !vm.symbols.values().any(|s| *s == v))
}

/// Something with the methods of a set: its size, `has` and `keys`.
struct Like {
    o: Value,
    size: f64,
    has: Value,
    keys: Value,
}
fn like(vm: &mut Vm, v: Value) -> Res<Like> {
    let Some(o) = v.to_obj() else {
        let s = vm.show(v);
        return vm.type_err(&format!("{s} is not an object"));
    };
    let size = vm.get(o, a::SIZE)?;
    let n = vm.to_num(size)?;
    if n.is_nan() {
        return vm.type_err("The 'size' property must be a number");
    }
    if n.trunc() < 0.0 {
        return vm.range_err("The 'size' property must not be negative");
    }
    let has = vm.get(o, a::HAS)?;
    if !has.is_callable() {
        return vm.type_err("The 'has' property must be a function");
    }
    let keys = vm.get(o, a::KEYS)?;
    if !keys.is_callable() {
        return vm.type_err("The 'keys' property must be a function");
    }
    Ok(Like { o: v, size: n.trunc(), has, keys })
}
impl Like {
    fn has(&self, vm: &mut Vm, v: Value) -> Res<bool> {
        let r = vm.call(self.has, self.o, &[v])?;
        Ok(vm.truthy(r))
    }
    /// Go over the keys, until the function has had enough.
    fn each(&self, vm: &mut Vm, mut f: impl FnMut(&mut Vm, Value) -> Res<bool>) -> Res<()> {
        let it = vm.call(self.keys, self.o, &[])?;
        let Some(o) = it.to_obj() else { return vm.type_err("The result of 'keys' is not an object") };
        let next = vm.get(o, a::NEXT)?;
        loop {
            let r = vm.call(next, it, &[])?;
            let Some(v) = vm.iter_result(r)? else { return Ok(()) };
            if !f(vm, v)? {
                return vm.close_iterator(it);
            }
        }
    }
}
fn new_set(vm: &mut Vm, from: Option<&MapData>) -> (Value, &'static mut MapData) {
    let p = vm.realm.proto(P::Set);
    let o = vm.object_of(Class::Set, Some(p), Data::Map(Box::default()));
    let m = o.map().unwrap();
    if let Some(f) = from {
        f.entries.iter().filter(|e| !e.0.is_empty()).for_each(|e| m.set(vm, e.0, UNDEFINED));
    }
    (Value::obj(o), m)
}
/// The entries of a set, one after the other as they are at the time.
fn over(vm: &mut Vm, m: &MapData, mut f: impl FnMut(&mut Vm, Value) -> Res<bool>) -> Res<()> {
    let mut at = 0;
    while let Some((k, _, n)) = m.after(at) {
        at = n;
        if !f(vm, k)? {
            break;
        }
    }
    Ok(())
}

/// Fill a new collection from what its constructor was given.
fn fill(vm: &mut Vm, o: Gc<Obj>, from: Value, pairs: bool) -> Res {
    let v = Value::obj(o);
    if from.is_nullish() {
        return Ok(v);
    }
    let add = vm.get(o, if pairs { a::SET } else { a::ADD })?;
    if !add.is_callable() {
        return vm.not_callable(add);
    }
    vm.iterate(from, |vm, e| {
        if !pairs {
            return vm.call(add, v, &[e]).map(|_| ());
        }
        let Some(e) = e.to_obj() else {
            let s = vm.show(e);
            return vm.type_err(&format!("Iterator value {s} is not an entry object"));
        };
        let k = vm.get(e, Key::index(0))?;
        let x = vm.get(e, Key::index(1))?;
        vm.call(add, v, &[k, x]).map(|_| ())
    })?;
    Ok(v)
}

pub fn setup(vm: &mut Vm) {
    // Map.
    let p = vm.proto_object(P::Map, P::Object);
    let c = vm.constructor(P::Map, "Map", 0, |vm, _, args| {
        vm.need_new("Map")?;
        let o = vm.object_for(vm.new_target, P::Map, Class::Map, Data::Map(Box::default()))?;
        fill(vm, o, args.get(0), true)
    });
    vm.species_on(c);
    vm.method_on(c, "groupBy", 2, |vm, _, args| {
        let mut hold = List::new();
        let g = vm.group(args.get(0), args.get(1), true)?;
        g.iter().for_each(|x| hold.extend([x.0, Value::obj(x.1)]));
        let p = vm.realm.proto(P::Map);
        let o = vm.object_of(Class::Map, Some(p), Data::Map(Box::default()));
        let m = o.map().unwrap();
        g.into_iter().for_each(|(k, v)| m.set(vm, k, Value::obj(v)));
        Ok(Value::obj(o))
    });
    macro_rules! map {
        ($vm:ident, $this:ident, $n:literal) => {
            data($vm, $this, Class::Map, concat!("Map.prototype.", $n))?
        };
    }
    vm.methods_on(
        p,
        &[
            ("get", 1, |vm, this, args| Ok(map!(vm, this, "get").get(vm, args.get(0)).unwrap_or(UNDEFINED))),
            ("set", 2, |vm, this, args| {
                map!(vm, this, "set").set(vm, args.get(0), args.get(1));
                Ok(this)
            }),
            ("has", 1, |vm, this, args| Ok(Value::bool(map!(vm, this, "has").has(vm, args.get(0))))),
            ("delete", 1, |vm, this, args| Ok(Value::bool(map!(vm, this, "delete").delete(vm, args.get(0))))),
            ("clear", 0, |vm, this, _| {
                map!(vm, this, "clear").clear();
                Ok(UNDEFINED)
            }),
            ("getOrInsert", 2, |vm, this, args| {
                let m = map!(vm, this, "getOrInsert");
                if let Some(v) = m.get(vm, args.get(0)) {
                    return Ok(v);
                }
                m.set(vm, args.get(0), args.get(1));
                Ok(args.get(1))
            }),
            ("getOrInsertComputed", 2, |vm, this, args| {
                let m = map!(vm, this, "getOrInsertComputed");
                if !args.get(1).is_callable() {
                    return vm.not_callable(args.get(1));
                }
                if let Some(v) = m.get(vm, args.get(0)) {
                    return Ok(v);
                }
                let v = vm.call(args.get(1), UNDEFINED, &[args.get(0)])?;
                m.set(vm, args.get(0), v);
                Ok(v)
            }),
            ("forEach", 1, |vm, this, args| {
                let m = map!(vm, this, "forEach");
                if !args.get(0).is_callable() {
                    return vm.not_callable(args.get(0));
                }
                let mut at = 0;
                while let Some((k, v, n)) = m.after(at) {
                    at = n;
                    vm.call(args.get(0), args.get(1), &[v, k, this])?;
                }
                Ok(UNDEFINED)
            }),
            ("keys", 0, |vm, this, _| {
                map!(vm, this, "keys");
                Ok(vm.iter_object(P::MapIterator, IterData::Table(this, 0, 0)))
            }),
            ("values", 0, |vm, this, _| {
                map!(vm, this, "values");
                Ok(vm.iter_object(P::MapIterator, IterData::Table(this, 0, 1)))
            }),
        ],
    );
    let e = vm.method_on(p, "entries", 0, |vm, this, _| {
        map!(vm, this, "entries");
        Ok(vm.iter_object(P::MapIterator, IterData::Table(this, 0, 2)))
    });
    vm.put(p, sym::ITERATOR, e, HIDDEN);
    vm.getter_on(p, a::SIZE, |vm, this, _| Ok(Value::int(map!(vm, this, "size").size as i32)));
    vm.tag(p, "Map");

    // Set.
    let p = vm.proto_object(P::Set, P::Object);
    let c = vm.constructor(P::Set, "Set", 0, |vm, _, args| {
        vm.need_new("Set")?;
        let o = vm.object_for(vm.new_target, P::Set, Class::Set, Data::Map(Box::default()))?;
        fill(vm, o, args.get(0), false)
    });
    vm.species_on(c);
    macro_rules! set {
        ($vm:ident, $this:ident, $n:literal) => {
            data($vm, $this, Class::Set, concat!("Set.prototype.", $n))?
        };
    }
    vm.methods_on(
        p,
        &[
            ("add", 1, |vm, this, args| {
                set!(vm, this, "add").set(vm, args.get(0), UNDEFINED);
                Ok(this)
            }),
            ("has", 1, |vm, this, args| Ok(Value::bool(set!(vm, this, "has").has(vm, args.get(0))))),
            ("delete", 1, |vm, this, args| Ok(Value::bool(set!(vm, this, "delete").delete(vm, args.get(0))))),
            ("clear", 0, |vm, this, _| {
                set!(vm, this, "clear").clear();
                Ok(UNDEFINED)
            }),
            ("forEach", 1, |vm, this, args| {
                let m = set!(vm, this, "forEach");
                if !args.get(0).is_callable() {
                    return vm.not_callable(args.get(0));
                }
                over(vm, m, |vm, k| vm.call(args.get(0), args.get(1), &[k, k, this]).map(|_| true))?;
                Ok(UNDEFINED)
            }),
            ("entries", 0, |vm, this, _| {
                set!(vm, this, "entries");
                Ok(vm.iter_object(P::SetIterator, IterData::Table(this, 0, 2)))
            }),
            ("union", 1, |vm, this, args| {
                let m = set!(vm, this, "union");
                let o = like(vm, args.get(0))?;
                let (v, out) = new_set(vm, Some(m));
                o.each(vm, |vm, k| {
                    out.set(vm, k, UNDEFINED);
                    Ok(true)
                })?;
                Ok(v)
            }),
            ("intersection", 1, |vm, this, args| {
                let m = set!(vm, this, "intersection");
                let o = like(vm, args.get(0))?;
                let (v, out) = new_set(vm, None);
                if m.size as f64 <= o.size {
                    over(vm, m, |vm, k| {
                        if o.has(vm, k)? {
                            out.set(vm, k, UNDEFINED);
                        }
                        Ok(true)
                    })?;
                } else {
                    o.each(vm, |vm, k| {
                        if m.has(vm, k) {
                            out.set(vm, k, UNDEFINED);
                        }
                        Ok(true)
                    })?;
                }
                Ok(v)
            }),
            ("difference", 1, |vm, this, args| {
                let m = set!(vm, this, "difference");
                let o = like(vm, args.get(0))?;
                let (v, out) = new_set(vm, Some(m));
                if m.size as f64 <= o.size {
                    over(vm, m, |vm, k| {
                        if o.has(vm, k)? {
                            out.delete(vm, k);
                        }
                        Ok(true)
                    })?;
                } else {
                    o.each(vm, |vm, k| {
                        out.delete(vm, k);
                        Ok(true)
                    })?;
                }
                Ok(v)
            }),
            ("symmetricDifference", 1, |vm, this, args| {
                let m = set!(vm, this, "symmetricDifference");
                let o = like(vm, args.get(0))?;
                let (v, out) = new_set(vm, Some(m));
                o.each(vm, |vm, k| {
                    if m.has(vm, k) {
                        out.delete(vm, k);
                    } else {
                        out.set(vm, k, UNDEFINED);
                    }
                    Ok(true)
                })?;
                Ok(v)
            }),
            ("isSubsetOf", 1, |vm, this, args| {
                let m = set!(vm, this, "isSubsetOf");
                let o = like(vm, args.get(0))?;
                let mut ok = m.size as f64 <= o.size;
                if ok {
                    over(vm, m, |vm, k| {
                        ok = o.has(vm, k)?;
                        Ok(ok)
                    })?;
                }
                Ok(Value::bool(ok))
            }),
            ("isSupersetOf", 1, |vm, this, args| {
                let m = set!(vm, this, "isSupersetOf");
                let o = like(vm, args.get(0))?;
                let mut ok = m.size as f64 >= o.size;
                if ok {
                    o.each(vm, |vm, k| {
                        ok = m.has(vm, k);
                        Ok(ok)
                    })?;
                }
                Ok(Value::bool(ok))
            }),
            ("isDisjointFrom", 1, |vm, this, args| {
                let m = set!(vm, this, "isDisjointFrom");
                let o = like(vm, args.get(0))?;
                let mut ok = true;
                if m.size as f64 <= o.size {
                    over(vm, m, |vm, k| {
                        ok = !o.has(vm, k)?;
                        Ok(ok)
                    })?;
                } else {
                    o.each(vm, |vm, k| {
                        ok = !m.has(vm, k);
                        Ok(ok)
                    })?;
                }
                Ok(Value::bool(ok))
            }),
        ],
    );
    let v = vm.method_on(p, "values", 0, |vm, this, _| {
        set!(vm, this, "values");
        Ok(vm.iter_object(P::SetIterator, IterData::Table(this, 0, 1)))
    });
    vm.put(p, a::KEYS, v, HIDDEN);
    vm.put(p, sym::ITERATOR, v, HIDDEN);
    vm.getter_on(p, a::SIZE, |vm, this, _| Ok(Value::int(set!(vm, this, "size").size as i32)));
    vm.tag(p, "Set");

    // Their iterators.
    fn next(vm: &mut Vm, this: Value, set: bool) -> Res {
        let name = if set { "Set Iterator.prototype.next" } else { "Map Iterator.prototype.next" };
        let Some(IterData::Table(t, at, kind)) = this.to_obj().and_then(|o| o.iter()) else { return vm.incompatible(name, this) };
        let Some(o) = t.to_obj() else { return Ok(vm.result_object(UNDEFINED, true)) };
        if (o.class == Class::Set) != set {
            return vm.incompatible(name, this);
        }
        let Some((k, v, n)) = o.map().unwrap().after(*at) else {
            *t = UNDEFINED;
            return Ok(vm.result_object(UNDEFINED, true));
        };
        *at = n;
        let v = if set { k } else { v };
        let out = match *kind {
            0 => k,
            1 => v,
            _ => Value::obj(vm.array(vec![k, v])),
        };
        Ok(vm.result_object(out, false))
    }
    let i = vm.proto_object(P::MapIterator, P::Iterator);
    vm.method_on(i, "next", 0, |vm, this, _| next(vm, this, false));
    vm.tag(i, "Map Iterator");
    let i = vm.proto_object(P::SetIterator, P::Iterator);
    vm.method_on(i, "next", 0, |vm, this, _| next(vm, this, true));
    vm.tag(i, "Set Iterator");

    // The weak ones.
    let p = vm.proto_object(P::WeakMap, P::Object);
    vm.constructor(P::WeakMap, "WeakMap", 0, |vm, _, args| {
        vm.need_new("WeakMap")?;
        let o = vm.object_for(vm.new_target, P::WeakMap, Class::WeakMap, Data::Weak(Box::new(WeakData::Map(QuickMap::default()))))?;
        fill(vm, o, args.get(0), true)
    });
    macro_rules! wmap {
        ($vm:ident, $this:ident, $n:literal) => {
            weak($vm, $this, Class::WeakMap, concat!("WeakMap.prototype.", $n))?
        };
    }
    vm.methods_on(
        p,
        &[
            ("get", 1, |vm, this, args| Ok(wmap!(vm, this, "get").get(&args.get(0).0).map_or(UNDEFINED, |e| e.1))),
            ("set", 2, |vm, this, args| {
                let m = wmap!(vm, this, "set");
                if !holdable(vm, args.get(0)) {
                    return vm.type_err("Invalid value used as weak map key");
                }
                vm.core.heap.since += 40;
                m.insert(args.get(0).0, (args.get(0), args.get(1)));
                Ok(this)
            }),
            ("has", 1, |vm, this, args| Ok(Value::bool(wmap!(vm, this, "has").contains_key(&args.get(0).0)))),
            ("delete", 1, |vm, this, args| Ok(Value::bool(wmap!(vm, this, "delete").remove(&args.get(0).0).is_some()))),
        ],
    );
    vm.tag(p, "WeakMap");
    let p = vm.proto_object(P::WeakSet, P::Object);
    vm.constructor(P::WeakSet, "WeakSet", 0, |vm, _, args| {
        vm.need_new("WeakSet")?;
        let o = vm.object_for(vm.new_target, P::WeakSet, Class::WeakSet, Data::Weak(Box::new(WeakData::Map(QuickMap::default()))))?;
        fill(vm, o, args.get(0), false)
    });
    macro_rules! wset {
        ($vm:ident, $this:ident, $n:literal) => {
            weak($vm, $this, Class::WeakSet, concat!("WeakSet.prototype.", $n))?
        };
    }
    vm.methods_on(
        p,
        &[
            ("add", 1, |vm, this, args| {
                let m = wset!(vm, this, "add");
                if !holdable(vm, args.get(0)) {
                    return vm.type_err("Invalid value used in weak set");
                }
                vm.core.heap.since += 40;
                m.insert(args.get(0).0, (args.get(0), UNDEFINED));
                Ok(this)
            }),
            ("has", 1, |vm, this, args| Ok(Value::bool(wset!(vm, this, "has").contains_key(&args.get(0).0)))),
            ("delete", 1, |vm, this, args| Ok(Value::bool(wset!(vm, this, "delete").remove(&args.get(0).0).is_some()))),
        ],
    );
    vm.tag(p, "WeakSet");
    let p = vm.proto_object(P::WeakRef, P::Object);
    vm.constructor(P::WeakRef, "WeakRef", 1, |vm, _, args| {
        vm.need_new("WeakRef")?;
        if !holdable(vm, args.get(0)) {
            return vm.type_err("WeakRef: target must be an object");
        }
        vm.object_for(vm.new_target, P::WeakRef, Class::WeakRef, Data::Weak(Box::new(WeakData::Ref(args.get(0))))).map(Value::obj)
    });
    vm.method_on(p, "deref", 0, |vm, this, _| match this.to_obj().and_then(|o| o.weak()) {
        Some(WeakData::Ref(v)) => Ok(*v),
        _ => vm.incompatible("WeakRef.prototype.deref", this),
    });
    vm.tag(p, "WeakRef");
    let p = vm.proto_object(P::FinalizationRegistry, P::Object);
    vm.constructor(P::FinalizationRegistry, "FinalizationRegistry", 1, |vm, _, args| {
        vm.need_new("FinalizationRegistry")?;
        if !args.get(0).is_callable() {
            return vm.type_err("FinalizationRegistry: cleanup must be callable");
        }
        vm.object_for(vm.new_target, P::FinalizationRegistry, Class::Finalization, Data::Weak(Box::new(WeakData::Registry(args.get(0), Vec::new())))).map(Value::obj)
    });
    vm.methods_on(
        p,
        &[
            ("register", 2, |vm, this, args| {
                let Some(WeakData::Registry(_, cells)) = this.to_obj().and_then(|o| o.weak()) else { return vm.incompatible("FinalizationRegistry.prototype.register", this) };
                if !holdable(vm, args.get(0)) {
                    return vm.type_err("FinalizationRegistry.prototype.register: invalid target");
                }
                if args.get(0) == args.get(1) {
                    return vm.type_err("FinalizationRegistry.prototype.register: target and holdings must not be same");
                }
                if !args.get(2).is_undef() && !holdable(vm, args.get(2)) {
                    return vm.type_err("Invalid unregister token");
                }
                cells.push((args.get(0), args.get(1), args.get(2)));
                Ok(UNDEFINED)
            }),
            ("unregister", 1, |vm, this, args| {
                let Some(WeakData::Registry(_, cells)) = this.to_obj().and_then(|o| o.weak()) else { return vm.incompatible("FinalizationRegistry.prototype.unregister", this) };
                if !holdable(vm, args.get(0)) {
                    return vm.type_err("Invalid unregister token");
                }
                let n = cells.len();
                cells.retain(|c| c.2 != args.get(0));
                Ok(Value::bool(cells.len() < n))
            }),
        ],
    );
    vm.tag(p, "FinalizationRegistry");
}
