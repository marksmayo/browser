//! The built-in objects.

pub mod array;
pub mod collections;
pub mod date;
pub mod iterator;
pub mod json;
pub mod number;
pub mod object;
pub mod promise;
pub mod proxy;
pub mod regexp;
pub mod string;
pub mod temporal;
pub mod typed;

use crate::atoms::*;
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;
use std::rc::Rc;

pub type Host = Rc<dyn Fn(&mut Vm, Value, Args) -> Res>;

impl Vm {
    pub fn native_with(&mut self, name: Value, len: u32, f: NativeFn, host: Option<Host>, ctor: bool) -> Gc<Obj> {
        let s = self.realm.fn_shapes[2];
        let realm = self.realm;
        let mut o = self.core.heap.obj(Class::Function, s, Data::Native(Box::new(Native { f, realm, data: Vec::new(), host })));
        o.flags |= CALLABLE | if ctor { CONSTRUCTOR } else { 0 };
        o.set_slot(0, Value::int(len as i32));
        o.set_slot(1, name);
        o
    }
    pub fn native(&mut self, name: &str, len: u32, f: NativeFn) -> Gc<Obj> {
        let n = self.str(name);
        self.native_with(n, len, f, None, false)
    }
    /// A function that is a Rust closure. It must not hold values: those go into its `data`.
    pub fn host_function(&mut self, name: &str, len: u32, f: Host) -> Gc<Obj> {
        let n = self.str(name);
        self.native_with(n, len, |_, _, _| Ok(UNDEFINED), Some(f), false)
    }
    /// A function with some values of its own.
    pub fn native_data(&mut self, name: &str, len: u32, f: NativeFn, data: &[Value]) -> Value {
        let o = self.native(name, len, f);
        o.native().unwrap().data.extend_from_slice(data);
        Value::obj(o)
    }
    /// What the running native function was made with.
    #[inline]
    pub fn data(&self, i: usize) -> Value {
        self.callee.as_obj().native().unwrap().data[i]
    }
    pub fn set_data(&mut self, i: usize, v: Value) {
        self.callee.as_obj().native().unwrap().data[i] = v;
    }

    pub fn method_on(&mut self, o: Gc<Obj>, name: &str, len: u32, f: NativeFn) -> Value {
        let n = self.native(name, len, f);
        self.put_name(o, name, Value::obj(n), HIDDEN);
        Value::obj(n)
    }
    pub fn methods_on(&mut self, o: Gc<Obj>, list: &[(&str, u32, NativeFn)]) {
        for &(n, l, f) in list {
            self.method_on(o, n, l, f);
        }
    }
    pub fn symbol_method(&mut self, o: Gc<Obj>, k: Key, name: &str, len: u32, f: NativeFn, flags: u8) -> Value {
        let n = self.native(name, len, f);
        self.put(o, k, Value::obj(n), flags);
        Value::obj(n)
    }
    pub fn getter_on(&mut self, o: Gc<Obj>, k: Key, f: NativeFn) {
        let n = self.function_name(k);
        let name = format!("get {}", n.as_str());
        let g = self.native(&name, 0, f);
        self.put_accessor(o, k, Some(Value::obj(g)), None, CONFIGURABLE);
    }
    pub fn getters_on(&mut self, o: Gc<Obj>, list: &[(&str, NativeFn)]) {
        for &(n, f) in list {
            let k = self.core.intern_str(n);
            self.getter_on(o, k, f);
        }
    }
    pub fn tag(&mut self, o: Gc<Obj>, name: &str) {
        let t = self.str(name);
        self.put(o, sym::TO_STRING_TAG, t, CONFIGURABLE);
    }
    /// Make the prototype of a built-in class.
    pub fn proto_object(&mut self, p: P, parent: P) -> Gc<Obj> {
        let up = self.realm.proto(parent);
        let o = self.object_of(Class::Object, Some(up), Data::None);
        let mut r = self.realm;
        r.set_proto(p, o);
        o
    }
    /// Make the constructor for a prototype, and a global variable for it.
    pub fn constructor(&mut self, p: P, name: &str, len: u32, f: NativeFn) -> Gc<Obj> {
        self.constructor_on(self.realm.global, p, name, len, f)
    }
    /// The same as a property of some object.
    pub fn constructor_on(&mut self, holder: Gc<Obj>, p: P, name: &str, len: u32, f: NativeFn) -> Gc<Obj> {
        let n = self.str(name);
        let c = self.native_with(n, len, f, None, true);
        let mut r = self.realm;
        let proto = r.proto(p);
        self.put(c, a::PROTOTYPE, Value::obj(proto), 0);
        self.put(proto, a::CONSTRUCTOR, Value::obj(c), HIDDEN);
        r.ctors[p as usize] = Value::obj(c);
        self.put_name(holder, name, Value::obj(c), HIDDEN);
        c
    }
    pub fn species_on(&mut self, c: Gc<Obj>) {
        self.getter_on(c, sym::SPECIES, |_, this, _| Ok(this));
    }
    /// Throws unless `new` is used.
    pub fn need_new(&mut self, name: &str) -> Res<()> {
        if self.new_target.is_undef() { self.type_err(&format!("Constructor {name} requires 'new'")) } else { Ok(()) }
    }
    pub fn incompatible<T>(&mut self, method: &str, v: Value) -> Res<T> {
        let s = self.show(v);
        self.type_err(&format!("Method {method} called on incompatible receiver {s}"))
    }
    pub fn random(&mut self) -> f64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn text_value(&mut self, k: Key) -> Value {
        self.core.atoms.list[k.0 as usize]
    }
}

pub fn setup(vm: &mut Vm) {
    let mut r = vm.realm;
    let object = r.proto(P::Object);
    // Functions first: everything else is made of them.
    let root = vm.root_shape(Some(object));
    let mut fp = vm.core.heap.obj(Class::Function, root, Data::Native(Box::new(Native { f: |_, _, _| Ok(UNDEFINED), realm: r, data: Vec::new(), host: None })));
    fp.flags |= CALLABLE;
    r.set_proto(P::Function, fp);
    let empty = Value::str(vm.empty);
    vm.put(fp, a::LENGTH, Value::int(0), CONFIGURABLE);
    vm.put(fp, a::NAME, empty, CONFIGURABLE);
    let gen_fn = vm.proto_object(P::GeneratorFunction, P::Function);
    let async_gen_fn = vm.proto_object(P::AsyncGeneratorFunction, P::Function);
    let async_fn = vm.proto_object(P::AsyncFunction, P::Function);
    for (i, proto, last) in [(0, fp, Some(WRITABLE)), (1, fp, Some(0)), (2, fp, None), (3, gen_fn, Some(WRITABLE)), (4, async_fn, None), (5, async_gen_fn, Some(WRITABLE))] {
        let mut s = vm.root_shape(Some(proto));
        for k in [a::LENGTH, a::NAME] {
            s = vm.transition(s, k, CONFIGURABLE);
        }
        if let Some(f) = last {
            s = vm.transition(s, a::PROTOTYPE, f);
        }
        r.fn_shapes[i] = s;
    }
    r.object_shape = root;
    let s = vm.transition(root, a::VALUE, ALL);
    r.iter_shape = vm.transition(s, a::DONE, ALL);
    let s = vm.transition(root, a::LENGTH, HIDDEN);
    r.args_shape = vm.transition(s, sym::ITERATOR, HIDDEN);
    r.args_callee_shape = vm.transition(r.args_shape, a::CALLEE_, HIDDEN);

    object::setup(vm);
    iterator::setup(vm);
    array::setup(vm);
    string::setup(vm);
    number::setup(vm);
    date::setup(vm);
    regexp::setup(vm);
    collections::setup(vm);
    promise::setup(vm);
    proxy::setup(vm);
    typed::setup(vm);
    json::setup(vm);
    // Large and seldom used: see `Vm::lazy_proto`.
    vm.put_name(r.global, "Temporal", EMPTY, HIDDEN);
    iterator::setup_generators(vm);
}
