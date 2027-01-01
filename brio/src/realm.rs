//! A world of its own for scripts: a global object and a set of built-in objects. A page has one,
//! and so does each of its frames.

use crate::atoms::*;
use crate::heap::{Heap, LIVE};
use crate::value::*;
use crate::vm::Vm;

macro_rules! protos {
    ($($name:ident),* $(,)?) => {
        /// The built-in objects that others inherit from.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u8)]
        pub enum P { $($name),*, Count }
    };
}

protos! {
    Object, Function, Array, String, Number, Boolean, Symbol, BigInt,
    Error, TypeError, RangeError, SyntaxError, ReferenceError, EvalError, URIError, AggregateError, SuppressedError,
    Iterator, ArrayIterator, StringIterator, MapIterator, SetIterator, RegExpStringIterator, WrapIterator, IteratorHelper,
    AsyncIterator, AsyncFromSync, Generator, AsyncGenerator, GeneratorFunction, AsyncGeneratorFunction, AsyncFunction,
    Promise, RegExp, Date, Map, Set, WeakMap, WeakSet, WeakRef, FinalizationRegistry,
    ArrayBuffer, SharedArrayBuffer, DataView, TypedArray,
    Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, BigInt64Array, BigUint64Array,
    Float16Array, Float32Array, Float64Array,
    Instant, ZonedDateTime, PlainDateTime, PlainDate, PlainTime, PlainYearMonth, PlainMonthDay, Duration,
}

#[repr(C)]
pub struct Realm {
    pub mark: u8,
    pub global: Gc<Obj>,
    /// What `this` is outside of functions: the global object, or a stand-in for it.
    pub this: Value,
    protos: [Value; P::Count as usize],
    pub ctors: [Value; P::Count as usize],
    /// Variables that scripts declare with `let`, `const` and `class`.
    pub lex: Vec<Value>,
    pub lex_map: QuickMap<Key, (u32, bool)>,
    pub object_shape: Gc<Shape>,
    pub array_shape: Gc<Shape>,
    pub iter_shape: Gc<Shape>,
    pub args_shape: Gc<Shape>,
    /// The same with `callee`, as sloppy functions have it.
    pub args_callee_shape: Gc<Shape>,
    /// Of functions: ordinary ones, classes, those without prototype, generators, async functions
    /// and async generators.
    pub fn_shapes: [Gc<Shape>; 6],
    pub has_instance: Value,
    /// `Function.prototype.apply` and `call` as they were made.
    pub fn_apply: Value,
    pub fn_call: Value,
    pub array_values: Value,
    pub array_next: Value,
    pub thrower: Value,
    pub eval: Value,
    pub promise_then: Value,
    pub regexp_exec: Value,
    /// `Temporal`, once there is one.
    pub temporal: Value,
    /// Of regular expressions, and of their prototype, as they are made.
    pub regexp_shape: Gc<Shape>,
    pub regexp_proto_shape: Gc<Shape>,
    /// Of what a match gives: an array with `index`, `input` and `groups`.
    pub match_shape: Gc<Shape>,
    /// For the program around the engine.
    pub host: Vec<Value>,
}

impl Realm {
    pub fn proto(&self, p: P) -> Gc<Obj> {
        self.protos[p as usize].as_obj()
    }
    pub fn ctor(&self, p: P) -> Value {
        self.ctors[p as usize]
    }
    pub fn set_proto(&mut self, p: P, o: Gc<Obj>) {
        self.protos[p as usize] = Value::obj(o);
    }
    /// Is this the usual prototype of arrays, with nothing that elements could be found in?
    pub fn plain_array_proto(&self, p: Option<Gc<Obj>>) -> bool {
        let Some(p) = p else { return false };
        p == self.proto(P::Array) && p.elems.is_empty() && !p.has(SPARSE)
    }
    pub fn trace(&self, h: &mut Heap) {
        h.mark_obj(self.global);
        for l in [&self.protos[..], &self.ctors, &self.lex, &self.host] {
            l.iter().for_each(|&v| h.mark(v));
        }
        for v in [self.this, self.has_instance, self.fn_apply, self.fn_call, self.array_values, self.array_next, self.thrower, self.eval, self.promise_then, self.regexp_exec, self.temporal] {
            h.mark(v);
        }
        for s in [self.object_shape, self.array_shape, self.iter_shape, self.args_shape, self.args_callee_shape, self.match_shape, self.regexp_shape, self.regexp_proto_shape].iter().chain(&self.fn_shapes) {
            h.mark_shape(*s);
        }
    }
}

impl Vm {
    /// Make a world with all built-in objects.
    pub fn new_realm(&mut self) -> Gc<Realm> {
        let object = self.object_of(Class::Object, None, Data::None);
        let root = self.root_shape(Some(object));
        let global = self.core.heap.obj(Class::Object, root, Data::None);
        let r = self.core.heap.realms.alloc(Realm {
            mark: LIVE,
            global,
            this: Value::obj(global),
            protos: [UNDEFINED; P::Count as usize],
            ctors: [UNDEFINED; P::Count as usize],
            lex: Vec::new(),
            lex_map: QuickMap::default(),
            object_shape: root,
            array_shape: root,
            iter_shape: root,
            args_shape: root,
            args_callee_shape: root,
            fn_shapes: [root; 6],
            has_instance: UNDEFINED,
            fn_apply: UNDEFINED,
            fn_call: UNDEFINED,
            array_values: UNDEFINED,
            array_next: UNDEFINED,
            thrower: UNDEFINED,
            eval: UNDEFINED,
            promise_then: UNDEFINED,
            regexp_exec: UNDEFINED,
            temporal: UNDEFINED,
            regexp_shape: root,
            regexp_proto_shape: root,
            match_shape: root,
            host: Vec::new(),
        });
        self.realms.push(r);
        let old = std::mem::replace(&mut self.realm, r);
        let mut r = r;
        r.set_proto(P::Object, object);
        crate::builtins::setup(self);
        if !old.0.is_null() {
            self.realm = old;
        }
        r
    }
    /// The program around the engine no longer needs this world; what still uses it keeps it.
    pub fn drop_realm(&mut self, r: Gc<Realm>) {
        self.realms.retain(|x| *x != r);
    }
}
