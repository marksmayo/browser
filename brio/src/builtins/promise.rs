//! Promises and the jobs they leave to do.

use crate::atoms::*;
use crate::heap::Heap;
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Settled {
    No,
    Good,
    Bad,
}

/// Who is told of the result of a reaction: a promise, and the functions that settle it unless it
/// is one of our own.
#[derive(Clone, Copy)]
pub struct Tell {
    pub promise: Value,
    pub resolve: Value,
    pub reject: Value,
}

#[derive(Clone, Copy)]
pub enum Reaction {
    Then(Value, Value, Tell),
    /// An async function or generator goes on.
    Go(Gc<Obj>),
}

pub struct PromiseData {
    pub state: Settled,
    pub value: Value,
    pub handled: bool,
    pub reactions: Vec<Reaction>,
}

pub enum Job {
    /// Call a function with a value.
    Call(Value, Value),
    React(Reaction, bool, Value),
    /// A promise was resolved with something that has a `then`.
    Follow(Value, Value, Value),
}

impl Tell {
    const NOBODY: Tell = Tell { promise: UNDEFINED, resolve: UNDEFINED, reject: UNDEFINED };
    fn trace(&self, h: &mut Heap) {
        for v in [self.promise, self.resolve, self.reject] {
            h.mark(v);
        }
    }
}
impl Reaction {
    fn trace(&self, h: &mut Heap) {
        match self {
            Reaction::Then(a, b, t) => {
                h.mark(*a);
                h.mark(*b);
                t.trace(h);
            }
            Reaction::Go(g) => h.mark_obj(*g),
        }
    }
}
impl Job {
    pub fn trace(&self, h: &mut Heap) {
        match self {
            Job::Call(a, b) => {
                h.mark(*a);
                h.mark(*b);
            }
            Job::React(r, _, v) => {
                r.trace(h);
                h.mark(*v);
            }
            Job::Follow(a, b, c) => [a, b, c].into_iter().for_each(|v| h.mark(*v)),
        }
    }
}

impl PromiseData {
    pub fn new() -> PromiseData {
        PromiseData { state: Settled::No, value: UNDEFINED, handled: false, reactions: Vec::new() }
    }
    pub fn trace(&self, h: &mut Heap) {
        h.mark(self.value);
        self.reactions.iter().for_each(|r| r.trace(h));
    }
}
impl Default for PromiseData {
    fn default() -> Self {
        PromiseData::new()
    }
}

impl Vm {
    fn settle(&mut self, p: Gc<Obj>, ok: bool, v: Value) {
        let Some(d) = p.promise() else { return };
        if d.state != Settled::No {
            return;
        }
        d.state = if ok { Settled::Good } else { Settled::Bad };
        d.value = v;
        for r in std::mem::take(&mut d.reactions) {
            self.jobs.push_back(Job::React(r, ok, v));
        }
        if !ok && !d.handled {
            self.host.rejected(Value::obj(p), v, false);
        }
    }
    pub fn reject_promise(&mut self, p: Gc<Obj>, e: Value) {
        self.settle(p, false, e);
    }
    pub fn resolve_promise(&mut self, p: Gc<Obj>, v: Value) {
        let Some(o) = v.to_obj() else { return self.settle(p, true, v) };
        if o == p {
            let e = self.error(P::TypeError, "Chaining cycle detected for promise #<Promise>");
            return self.settle(p, false, e);
        }
        match self.get(o, a::THEN) {
            Err(e) => self.settle(p, false, e),
            Ok(f) if f.is_callable() => self.jobs.push_back(Job::Follow(Value::obj(p), v, f)),
            Ok(_) => self.settle(p, true, v),
        }
    }
    fn react(&mut self, p: Gc<Obj>, r: Reaction) {
        let Some(d) = p.promise() else { return };
        match d.state {
            Settled::No => d.reactions.push(r),
            s => {
                if s == Settled::Bad && !d.handled {
                    self.host.rejected(Value::obj(p), d.value, true);
                }
                self.jobs.push_back(Job::React(r, s == Settled::Good, d.value));
            }
        }
        d.handled = true;
    }
    /// Have functions called when a promise is settled; what they give settles another one.
    pub fn promise_then(&mut self, p: Gc<Obj>, ok: Value, bad: Value, out: Value) {
        self.react(p, Reaction::Then(ok, bad, Tell { promise: out, ..Tell::NOBODY }));
    }
    /// Go on with an async function when a value is there.
    pub fn await_value(&mut self, g: Gc<Obj>, v: Value) {
        match self.promise_of(v) {
            Ok(p) => self.react(p.as_obj(), Reaction::Go(g)),
            Err(e) => self.jobs.push_back(Job::React(Reaction::Go(g), false, e)),
        }
    }
    /// The promise that a value is, or one resolved with it.
    pub fn promise_of(&mut self, v: Value) -> Res {
        let c = self.realm.ctor(P::Promise);
        self.promise_by(c, v)
    }
    fn promise_by(&mut self, c: Value, v: Value) -> Res {
        if let Some(o) = v.to_obj().filter(|o| o.class == Class::Promise) {
            if self.get(o, a::CONSTRUCTOR)? == c {
                return Ok(v);
            }
        }
        if c == self.realm.ctor(P::Promise) {
            let p = self.new_promise();
            self.resolve_promise(p, v);
            return Ok(Value::obj(p));
        }
        let t = self.capability(c)?;
        self.call(t.resolve, UNDEFINED, &[v])?;
        Ok(t.promise)
    }

    /// The two functions that settle a promise, of which only the first call counts.
    pub fn resolvers(&mut self, p: Gc<Obj>) -> (Value, Value) {
        let done = Value::obj(self.object_of(Class::Object, None, Data::Prim(FALSE)));
        fn first(vm: &mut Vm) -> bool {
            let mut d = vm.data(1).as_obj();
            let y = d.prim() == Some(FALSE);
            d.data = Data::Prim(TRUE);
            y
        }
        let ok = self.native_data(
            "",
            1,
            |vm, _, args| {
                if first(vm) {
                    let p = vm.data(0).as_obj();
                    vm.resolve_promise(p, args.get(0));
                }
                Ok(UNDEFINED)
            },
            &[Value::obj(p), done],
        );
        let bad = self.native_data(
            "",
            1,
            |vm, _, args| {
                if first(vm) {
                    let p = vm.data(0).as_obj();
                    vm.reject_promise(p, args.get(0));
                }
                Ok(UNDEFINED)
            },
            &[Value::obj(p), done],
        );
        (ok, bad)
    }
    /// A new promise by some constructor, with the functions that settle it.
    pub fn capability(&mut self, c: Value) -> Res<Tell> {
        if !c.is_ctor() {
            let s = self.show(c);
            return self.type_err(&format!("{s} is not a constructor"));
        }
        if c == self.realm.ctor(P::Promise) {
            let p = self.new_promise();
            let (resolve, reject) = self.resolvers(p);
            return Ok(Tell { promise: Value::obj(p), resolve, reject });
        }
        let f = self.native_data(
            "",
            2,
            |vm, _, args| {
                if !vm.data(0).is_undef() || !vm.data(1).is_undef() {
                    return vm.type_err("Promise executor has already been invoked with non-undefined arguments");
                }
                vm.set_data(0, args.get(0));
                vm.set_data(1, args.get(1));
                Ok(UNDEFINED)
            },
            &[UNDEFINED, UNDEFINED],
        );
        let promise = self.make(c, &[f])?;
        let d = &f.as_obj().native().unwrap().data;
        let (resolve, reject) = (d[0], d[1]);
        if !resolve.is_callable() || !reject.is_callable() {
            return self.type_err("Promise resolve or reject function is not callable");
        }
        Ok(Tell { promise, resolve, reject })
    }
    fn tell(&mut self, t: Tell, r: Res) -> Res<()> {
        if t.resolve.is_undef() {
            if let Some(p) = t.promise.to_obj() {
                match r {
                    Ok(v) => self.resolve_promise(p, v),
                    Err(e) => self.reject_promise(p, e),
                }
            }
            return Ok(());
        }
        match r {
            Ok(v) => self.call(t.resolve, UNDEFINED, &[v])?,
            Err(e) => self.call(t.reject, UNDEFINED, &[e])?,
        };
        Ok(())
    }

    pub fn run_job(&mut self, j: Job) -> Res<()> {
        match j {
            Job::Call(f, v) => {
                self.call(f, UNDEFINED, &[v])?;
            }
            Job::React(Reaction::Go(g), ok, v) => self.continue_async(g, ok, v),
            Job::React(Reaction::Then(a, b, t), ok, v) => {
                let f = if ok { a } else { b };
                let r = if f.is_callable() {
                    self.call(f, UNDEFINED, &[v])
                } else if ok {
                    Ok(v)
                } else {
                    Err(v)
                };
                self.tell(t, r)?;
            }
            Job::Follow(p, v, then) => {
                let (ok, bad) = self.resolvers(p.as_obj());
                if let Err(e) = self.call(then, v, &[ok, bad]) {
                    self.call(bad, UNDEFINED, &[e])?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Many {
    All,
    Settled,
    Any,
    Race,
}

fn many(vm: &mut Vm, this: Value, args: Args, how: Many) -> Res {
    let t = vm.capability(this)?;
    let r = many_inner(vm, this, args.get(0), how, t);
    if let Err(e) = r {
        vm.call(t.reject, UNDEFINED, &[e])?;
    }
    Ok(t.promise)
}
fn many_inner(vm: &mut Vm, this: Value, list: Value, how: Many, t: Tell) -> Res<()> {
    let resolve = vm.get(this.as_obj(), a::RESOLVE)?;
    if !resolve.is_callable() {
        return vm.type_err("Promise resolve or reject function is not callable");
    }
    let values = vm.array(Vec::new());
    // How many are still out, one more while they are being asked.
    let left = Value::obj(vm.object_of(Class::Object, None, Data::Prim(Value::int(1))));
    let mut i = 0;
    /// One less to wait for: was it the last?
    fn less(left: Value) -> bool {
        let mut l = left.as_obj();
        let n = l.prim().unwrap().as_int() - 1;
        l.data = Data::Prim(Value::int(n));
        n == 0
    }
    fn finish(vm: &mut Vm, how: i32, values: Value, end: Value) -> Res {
        if how == Many::Any as i32 {
            let e = vm.error(P::AggregateError, "All promises were rejected");
            vm.put(e.as_obj(), a::ERRORS, values, HIDDEN);
            return vm.call(end, UNDEFINED, &[e]);
        }
        vm.call(end, UNDEFINED, &[values])
    }
    // Data: values, left, index, what to call in the end, how, and what of settled: 1 good, 2 bad.
    fn element(vm: &mut Vm, _: Value, args: Args) -> Res {
        let (values, left, i, end, how, kind) = (vm.data(0), vm.data(1), vm.data(2), vm.data(3), vm.data(4).as_int(), vm.data(5).as_int());
        if i.is_undef() {
            return Ok(UNDEFINED);
        }
        vm.set_data(2, UNDEFINED);
        let mut l = values.as_obj();
        let mut v = args.get(0);
        if kind > 0 {
            if l.elems[i.as_int() as usize] != UNDEFINED {
                return Ok(UNDEFINED);
            }
            let o = vm.object();
            let s = vm.str(if kind == 1 { "fulfilled" } else { "rejected" });
            vm.put(o, a::STATUS, s, ALL);
            vm.put(o, if kind == 1 { a::VALUE } else { a::REASON }, v, ALL);
            v = Value::obj(o);
        }
        l.elems[i.as_int() as usize] = v;
        if less(left) { finish(vm, how, values, end) } else { Ok(UNDEFINED) }
    }
    let end = if how == Many::Any { t.reject } else { t.resolve };
    vm.iterate(list, |vm, v| {
        let p = vm.call(resolve, this, &[v])?;
        let (mut ok, mut bad) = (t.resolve, t.reject);
        if how != Many::Race {
            let mut l = values;
            l.elems.push(UNDEFINED);
            l.len += 1;
            let mut le = left.as_obj();
            le.data = Data::Prim(Value::int(le.prim().unwrap().as_int() + 1));
            let base = [Value::obj(values), left, Value::int(i), end, Value::int(how as i32), Value::int(0)];
            let with = |k: i32| [base[0], base[1], base[2], base[3], base[4], Value::int(k)];
            match how {
                Many::All => ok = vm.native_data("", 1, element, &base),
                Many::Any => bad = vm.native_data("", 1, element, &base),
                _ => {
                    ok = vm.native_data("", 1, element, &with(1));
                    bad = vm.native_data("", 1, element, &with(2));
                }
            }
        }
        i += 1;
        vm.invoke_method(p, a::THEN, &[ok, bad])?;
        Ok(())
    })?;
    if how != Many::Race && less(left) {
        finish(vm, how as i32, Value::obj(values), end)?;
    }
    Ok(())
}

pub fn setup(vm: &mut Vm) {
    let mut r = vm.realm;
    let p = vm.proto_object(P::Promise, P::Object);
    let c = vm.constructor(P::Promise, "Promise", 1, |vm, _, args| {
        vm.need_new("Promise")?;
        if !args.get(0).is_callable() {
            let s = vm.show(args.get(0));
            return vm.type_err(&format!("Promise resolver {s} is not a function"));
        }
        let o = vm.object_for(vm.new_target, P::Promise, Class::Promise, Data::Promise(Box::default()))?;
        let (ok, bad) = vm.resolvers(o);
        if let Err(e) = vm.call(args.get(0), UNDEFINED, &[ok, bad]) {
            vm.call(bad, UNDEFINED, &[e])?;
        }
        Ok(Value::obj(o))
    });
    vm.species_on(c);
    fn need_obj(vm: &mut Vm, this: Value) -> Res<()> {
        if this.is_obj() { Ok(()) } else { vm.type_err("PromiseResolve called on non-object") }
    }
    vm.methods_on(
        c,
        &[
            ("all", 1, |vm, this, args| many(vm, this, args, Many::All)),
            ("allSettled", 1, |vm, this, args| many(vm, this, args, Many::Settled)),
            ("any", 1, |vm, this, args| many(vm, this, args, Many::Any)),
            ("race", 1, |vm, this, args| many(vm, this, args, Many::Race)),
            ("resolve", 1, |vm, this, args| {
                need_obj(vm, this)?;
                vm.promise_by(this, args.get(0))
            }),
            ("reject", 1, |vm, this, args| {
                need_obj(vm, this)?;
                let t = vm.capability(this)?;
                vm.call(t.reject, UNDEFINED, &[args.get(0)])?;
                Ok(t.promise)
            }),
            ("try", 1, |vm, this, args| {
                need_obj(vm, this)?;
                let t = vm.capability(this)?;
                match vm.call(args.get(0), UNDEFINED, args.from(1)) {
                    Ok(v) => vm.call(t.resolve, UNDEFINED, &[v])?,
                    Err(e) => vm.call(t.reject, UNDEFINED, &[e])?,
                };
                Ok(t.promise)
            }),
            ("withResolvers", 0, |vm, this, _| {
                need_obj(vm, this)?;
                let t = vm.capability(this)?;
                let o = vm.object();
                for (k, v) in [(a::PROMISE, t.promise), (a::RESOLVE, t.resolve), (a::REJECT, t.reject)] {
                    vm.put(o, k, v, ALL);
                }
                Ok(Value::obj(o))
            }),
        ],
    );
    r.promise_then = vm.method_on(p, "then", 2, |vm, this, args| {
        let Some(o) = this.to_obj().filter(|o| o.class == Class::Promise) else { return vm.incompatible("Promise.prototype.then", this) };
        let usual = vm.realm.ctor(P::Promise);
        let c = vm.species(o, usual)?;
        if c == usual {
            let out = Value::obj(vm.new_promise());
            vm.promise_then(o, args.get(0), args.get(1), out);
            return Ok(out);
        }
        let t = vm.capability(c)?;
        vm.react(o, Reaction::Then(args.get(0), args.get(1), t));
        Ok(t.promise)
    });
    vm.methods_on(
        p,
        &[
            ("catch", 1, |vm, this, args| vm.invoke_method(this, a::THEN, &[UNDEFINED, args.get(0)])),
            ("finally", 1, |vm, this, args| {
                let Some(o) = this.to_obj() else { return vm.incompatible("Promise.prototype.finally", this) };
                let usual = vm.realm.ctor(P::Promise);
                let c = vm.species(o, usual)?;
                let f = args.get(0);
                let (mut ok, mut bad) = (f, f);
                if f.is_callable() {
                    fn after(vm: &mut Vm, v: Value, good: bool) -> Res {
                        let (f, c) = (vm.data(0), vm.data(1));
                        let r = vm.call(f, UNDEFINED, &[])?;
                        let p = vm.promise_by(c, r)?;
                        let g = if good { vm.native_data("", 0, |vm, _, _| Ok(vm.data(0)), &[v]) } else { vm.native_data("", 0, |vm, _, _| Err(vm.data(0)), &[v]) };
                        vm.invoke_method(p, a::THEN, &[g])
                    }
                    ok = vm.native_data("", 1, |vm, _, args| after(vm, args.get(0), true), &[f, c]);
                    bad = vm.native_data("", 1, |vm, _, args| after(vm, args.get(0), false), &[f, c]);
                }
                vm.invoke_method(this, a::THEN, &[ok, bad])
            }),
        ],
    );
    vm.tag(p, "Promise");
}
