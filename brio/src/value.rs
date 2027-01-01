//! Values, and the cells of the heap: strings, symbols, big integers, scopes, shapes and objects.

use crate::code::Code;
use crate::realm::Realm;
use crate::vm::Vm;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

/// A JavaScript value in 64 bits. Numbers are stored as they are; everything else sits in the
/// range of NaNs that arithmetic never makes.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct Value(pub u64);

const TAG_INT: u64 = 0xfff9;
const TAG_MISC: u64 = 0xfffa;
const TAG_OBJ: u64 = 0xfffb;
const TAG_STR: u64 = 0xfffc;
const TAG_SYM: u64 = 0xfffd;
const TAG_BIG: u64 = 0xfffe;
const TAG_ENV: u64 = 0xffff;
const PTR: u64 = 0x0000_ffff_ffff_ffff;

/// Where in a value its kind lies, counted in pieces of sixteen bits, and the kinds that the
/// interpreter asks for there: it reads them from a register without the rest of the value.
pub const KIND_AT: usize = if cfg!(target_endian = "little") { 3 } else { 0 };
pub const KIND_INT: u16 = TAG_INT as u16;
pub const KIND_OBJ: u16 = TAG_OBJ as u16;

pub const UNDEFINED: Value = Value(TAG_MISC << 48);
pub const NULL: Value = Value(TAG_MISC << 48 | 1);
pub const FALSE: Value = Value(TAG_MISC << 48 | 2);
pub const TRUE: Value = Value(TAG_MISC << 48 | 3);
/// Not a value scripts can see: a hole in an array, a variable not yet initialised.
pub const EMPTY: Value = Value(TAG_MISC << 48 | 4);
/// Thrown through a generator that is told to return, so that its `finally` blocks run.
pub const FORCED: Value = Value(TAG_MISC << 48 | 5);

/// The outcome of anything that may throw.
pub type Res<T = Value> = Result<T, Value>;

impl Value {
    #[inline(always)]
    pub fn int(i: i32) -> Value {
        Value(TAG_INT << 48 | i as u32 as u64)
    }
    /// A number as it is, without looking whether it is a small integer.
    #[inline(always)]
    pub fn double(f: f64) -> Value {
        if f.is_nan() { Value(0x7ff8 << 48) } else { Value(f.to_bits()) }
    }
    #[inline(always)]
    pub fn num(f: f64) -> Value {
        let i = f as i32;
        if i as f64 == f && (i != 0 || f.is_sign_positive()) { Value::int(i) } else { Value::double(f) }
    }
    #[inline(always)]
    pub fn bool(b: bool) -> Value {
        if b { TRUE } else { FALSE }
    }
    #[inline(always)]
    pub fn obj(o: Gc<Obj>) -> Value {
        Value(TAG_OBJ << 48 | o.0 as u64)
    }
    #[inline(always)]
    pub fn str(s: Gc<Str>) -> Value {
        Value(TAG_STR << 48 | s.0 as u64)
    }
    pub fn sym(s: Gc<Sym>) -> Value {
        Value(TAG_SYM << 48 | s.0 as u64)
    }
    pub fn big(b: Gc<Big>) -> Value {
        Value(TAG_BIG << 48 | b.0 as u64)
    }
    #[inline(always)]
    pub fn env(e: Gc<Env>) -> Value {
        Value(TAG_ENV << 48 | e.0 as u64)
    }
    #[inline(always)]
    pub fn tag(self) -> u64 {
        self.0 >> 48
    }
    #[inline(always)]
    pub fn is_int(self) -> bool {
        self.tag() == TAG_INT
    }
    #[inline(always)]
    pub fn as_int(self) -> i32 {
        self.0 as i32
    }
    /// Does it point to a cell of the heap?
    #[inline(always)]
    pub fn is_cell(self) -> bool {
        self.0 >= TAG_OBJ << 48
    }
    /// Where the cell is that it points to.
    #[inline(always)]
    pub fn cell(self) -> *const u8 {
        (self.0 & PTR) as *const u8
    }
    #[inline(always)]
    pub fn is_double(self) -> bool {
        self.0 < TAG_INT << 48
    }
    #[inline(always)]
    pub fn is_num(self) -> bool {
        self.0 < TAG_MISC << 48
    }
    /// The number, of a value known to be one.
    #[inline(always)]
    pub fn as_num(self) -> f64 {
        if self.is_int() { self.as_int() as f64 } else { f64::from_bits(self.0) }
    }
    #[inline(always)]
    pub fn is_obj(self) -> bool {
        self.tag() == TAG_OBJ
    }
    #[inline(always)]
    pub fn is_str(self) -> bool {
        self.tag() == TAG_STR
    }
    pub fn is_sym(self) -> bool {
        self.tag() == TAG_SYM
    }
    pub fn is_big(self) -> bool {
        self.tag() == TAG_BIG
    }
    #[inline(always)]
    pub fn is_env(self) -> bool {
        self.tag() == TAG_ENV
    }
    #[inline(always)]
    pub fn is_undef(self) -> bool {
        self == UNDEFINED
    }
    pub fn is_null(self) -> bool {
        self == NULL
    }
    pub fn is_bool(self) -> bool {
        self == TRUE || self == FALSE
    }
    #[inline(always)]
    pub fn is_nullish(self) -> bool {
        self.0 & !1 == TAG_MISC << 48
    }
    #[inline(always)]
    pub fn is_empty(self) -> bool {
        self == EMPTY
    }
    #[inline(always)]
    pub fn as_obj(self) -> Gc<Obj> {
        Gc((self.0 & PTR) as *mut Obj)
    }
    #[inline(always)]
    pub fn as_str(self) -> Gc<Str> {
        Gc((self.0 & PTR) as *mut Str)
    }
    pub fn as_sym(self) -> Gc<Sym> {
        Gc((self.0 & PTR) as *mut Sym)
    }
    pub fn as_big(self) -> Gc<Big> {
        Gc((self.0 & PTR) as *mut Big)
    }
    #[inline(always)]
    pub fn as_env(self) -> Gc<Env> {
        Gc((self.0 & PTR) as *mut Env)
    }
    #[inline(always)]
    pub fn to_obj(self) -> Option<Gc<Obj>> {
        if self.is_obj() { Some(self.as_obj()) } else { None }
    }
    pub fn is_callable(self) -> bool {
        self.is_obj() && self.as_obj().flags & CALLABLE != 0
    }
    pub fn is_ctor(self) -> bool {
        self.is_obj() && self.as_obj().flags & CONSTRUCTOR != 0
    }
    /// The object as a value, or null.
    pub fn or_null(o: Option<Gc<Obj>>) -> Value {
        o.map_or(NULL, Value::obj)
    }
}

/// A pointer to a cell of the heap. The collector finds these in the machine stack by itself, so
/// they may be held freely in local variables, but in no Rust collection: that is what [`List`]
/// (crate::heap::List) is for.
#[repr(transparent)]
pub struct Gc<T>(pub *mut T);

impl<T> Clone for Gc<T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Gc<T> {}
impl<T> PartialEq for Gc<T> {
    #[inline(always)]
    fn eq(&self, o: &Self) -> bool {
        self.0 == o.0
    }
}
impl<T> Eq for Gc<T> {}
impl<T> Deref for Gc<T> {
    type Target = T;
    #[inline(always)]
    fn deref(&self) -> &T {
        unsafe { &*self.0 }
    }
}
impl<T> DerefMut for Gc<T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.0 }
    }
}

/// The name of a property: an interned string or a symbol, or an index below 2^31.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Key(pub u32);

pub type Atom = u32;

impl Key {
    pub const NONE: Key = Key(0);
    #[inline(always)]
    pub fn index(i: u32) -> Key {
        Key(i | 0x8000_0000)
    }
    #[inline(always)]
    pub fn is_index(self) -> bool {
        self.0 & 0x8000_0000 != 0
    }
    #[inline(always)]
    pub fn as_index(self) -> u32 {
        self.0 & 0x7fff_ffff
    }
}

pub enum Text {
    One(Box<[u8]>),
    Two(Box<[u16]>),
    /// Two strings joined, put together when somebody looks.
    Rope(Gc<Str>, Gc<Str>),
}

#[repr(C)]
pub struct Str {
    pub mark: u8,
    /// The key this string is as a property name, once somebody asked.
    pub key: Key,
    pub len: u32,
    pub text: Text,
}

/// The characters of a string that is in one piece.
#[derive(Clone, Copy)]
pub enum Chars<'a> {
    One(&'a [u8]),
    Two(&'a [u16]),
}

impl<'a> Chars<'a> {
    #[inline(always)]
    pub fn at(&self, i: usize) -> u16 {
        match self {
            Chars::One(s) => s[i] as u16,
            Chars::Two(s) => s[i],
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Chars::One(s) => s.len(),
            Chars::Two(s) => s.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn iter(self) -> impl DoubleEndedIterator<Item = u16> + 'a {
        (0..self.len()).map(move |i| self.at(i))
    }
    pub fn units(&self) -> Vec<u16> {
        match self {
            Chars::One(s) => s.iter().map(|&c| c as u16).collect(),
            Chars::Two(s) => s.to_vec(),
        }
    }
    pub fn slice(self, a: usize, b: usize) -> Chars<'a> {
        match self {
            Chars::One(s) => Chars::One(&s[a..b]),
            Chars::Two(s) => Chars::Two(&s[a..b]),
        }
    }
    pub fn same(self, o: Chars) -> bool {
        match (self, o) {
            (Chars::One(a), Chars::One(b)) => a == b,
            (Chars::Two(a), Chars::Two(b)) => a == b,
            _ => self.len() == o.len() && self.iter().eq(o.iter()),
        }
    }
    /// Where `o` first occurs, from `from` on.
    pub fn find(self, o: Chars, from: usize) -> Option<usize> {
        let (n, m) = (self.len(), o.len());
        if m == 0 {
            return (from <= n).then_some(from);
        }
        if m > n {
            return None;
        }
        let first = o.at(0);
        let mut i = from;
        while i + m <= n {
            if let Chars::One(s) = self {
                if first > 255 {
                    return None;
                }
                i += s[i..=n - m].iter().position(|&c| c as u16 == first)?;
            } else if self.at(i) != first {
                i += 1;
                continue;
            }
            if self.slice(i, i + m).same(o) {
                return Some(i);
            }
            i += 1;
        }
        None
    }
}

impl std::fmt::Display for Chars<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for c in char::decode_utf16(self.iter()) {
            write!(f, "{}", c.unwrap_or('\u{fffd}'))?;
        }
        Ok(())
    }
}

impl Gc<Str> {
    /// The characters, after joining what was only noted as joined.
    #[inline]
    pub fn chars(&self) -> Chars<'static> {
        // Cells do not move and flat text is never replaced, so it lives as long as the string.
        let s: &'static Str = unsafe { &*self.0 };
        match &s.text {
            Text::One(b) => Chars::One(b),
            Text::Two(b) => Chars::Two(b),
            Text::Rope(..) => {
                self.flatten();
                self.chars()
            }
        }
    }

    #[cold]
    fn flatten(&self) {
        let n = self.len as usize;
        let mut wide = false;
        // Ropes are mostly deep on the left, so this goes from the end.
        let mut todo = vec![*self];
        let mut leaves = Vec::new();
        while let Some(s) = todo.pop() {
            match &s.text {
                Text::Rope(a, b) => {
                    todo.push(*a);
                    todo.push(*b);
                }
                Text::Two(_) => {
                    wide = true;
                    leaves.push(s);
                }
                Text::One(_) => leaves.push(s),
            }
        }
        let text = if wide {
            let mut out = Vec::with_capacity(n);
            for l in leaves.iter().rev() {
                match &l.text {
                    Text::One(b) => out.extend(b.iter().map(|&c| c as u16)),
                    Text::Two(b) => out.extend_from_slice(b),
                    Text::Rope(..) => {}
                }
            }
            Text::Two(out.into())
        } else {
            let mut out = Vec::with_capacity(n);
            for l in leaves.iter().rev() {
                if let Text::One(b) = &l.text {
                    out.extend_from_slice(b);
                }
            }
            Text::One(out.into())
        };
        let mut me = *self;
        me.text = text;
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl std::fmt::Display for Gc<Str> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.chars().fmt(f)
    }
}

#[repr(C)]
pub struct Sym {
    pub mark: u8,
    /// A name in a class body that starts with #.
    pub private: bool,
    pub key: Key,
    pub about: Value,
}

#[repr(C)]
pub struct Big {
    pub mark: u8,
    pub n: crate::bigint::BigInt,
}

/// The variables of a scope that closures hold on to. Also used wherever a few values need a cell,
/// such as the getter and setter of an accessor property.
#[repr(C)]
pub struct Env {
    pub mark: u8,
    pub n: u32,
    pub parent: Value,
    /// At `inline`, or at an allocation when that is too small.
    pub slots: *mut Value,
    pub inline: [Value; 4],
}

impl Env {
    #[inline(always)]
    pub fn get(&self, i: usize) -> Value {
        debug_assert!(i < self.n as usize);
        unsafe { *self.slots.add(i) }
    }
    #[inline(always)]
    pub fn set(&mut self, i: usize, v: Value) {
        debug_assert!(i < self.n as usize);
        unsafe { *self.slots.add(i) = v }
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        if self.n > 4 {
            unsafe { drop(Vec::from_raw_parts(self.slots, 0, self.n as usize)) }
        }
    }
}

pub const WRITABLE: u8 = 1;
pub const ENUMERABLE: u8 = 2;
pub const CONFIGURABLE: u8 = 4;
/// The slot holds a scope with the getter and the setter.
pub const ACCESSOR: u8 = 8;
pub const ALL: u8 = WRITABLE | ENUMERABLE | CONFIGURABLE;
/// What built-in methods are: writable and configurable, but not listed.
pub const HIDDEN: u8 = WRITABLE | CONFIGURABLE;

/// Which properties an object has and in which slots. Objects made alike share their shape, which
/// lets the interpreter remember where it found something.
#[repr(C)]
pub struct Shape {
    pub mark: u8,
    /// Belongs to one object, and is changed in place.
    pub own: bool,
    pub count: u32,
    pub proto: Option<Gc<Obj>>,
    /// The property that this shape adds to its parent's.
    pub key: Key,
    pub flags: u8,
    pub parent: Option<Gc<Shape>>,
    pub next: Vec<(Key, u8, Gc<Shape>)>,
    pub table: Option<Box<Table>>,
}

/// The properties of a shape by key.
#[derive(Default, Clone)]
pub struct Table {
    pub entries: Vec<(Key, u8)>,
    /// Open addressing: places in `entries`, plus one.
    map: Vec<u32>,
    /// How many of the entries were deleted.
    pub gone: u32,
}

impl Table {
    pub fn of(entries: Vec<(Key, u8)>) -> Table {
        let mut t = Table { entries, ..Default::default() };
        if t.entries.len() > 8 {
            t.rebuild();
        }
        t
    }
    #[inline(always)]
    fn spot(&self, k: Key) -> usize {
        (k.0.wrapping_mul(0x9e37_79b1) >> 7) as usize & (self.map.len() - 1)
    }
    #[inline]
    pub fn find(&self, k: Key) -> Option<usize> {
        if self.map.is_empty() {
            return self.entries.iter().position(|e| e.0 == k);
        }
        let mut i = self.spot(k);
        loop {
            match self.map[i] {
                0 => return None,
                n if self.entries[n as usize - 1].0 == k => return Some(n as usize - 1),
                _ => i = (i + 1) & (self.map.len() - 1),
            }
        }
    }
    pub fn add(&mut self, k: Key, flags: u8) -> usize {
        self.entries.push((k, flags));
        let n = self.entries.len();
        if n > 8 && n * 2 > self.map.len() {
            self.rebuild();
        } else if !self.map.is_empty() {
            let mut i = self.spot(k);
            while self.map[i] != 0 {
                i = (i + 1) & (self.map.len() - 1);
            }
            self.map[i] = n as u32;
        }
        n - 1
    }
    fn rebuild(&mut self) {
        self.map = vec![0; (self.entries.len() * 4).next_power_of_two().max(32)];
        for n in 0..self.entries.len() {
            let k = self.entries[n].0;
            if k == Key::NONE {
                continue;
            }
            let mut i = self.spot(k);
            while self.map[i] != 0 {
                i = (i + 1) & (self.map.len() - 1);
            }
            self.map[i] = n as u32 + 1;
        }
    }
    /// Take a property out. Its slot stays, unused.
    pub fn remove(&mut self, at: usize) {
        self.entries[at] = (Key::NONE, 0);
        self.gone += 1;
    }
    /// Close the gaps; the slots must be moved alike.
    pub fn compact(&mut self) {
        self.entries.retain(|e| e.0 != Key::NONE);
        self.gone = 0;
        if self.entries.len() > 8 {
            self.rebuild();
        } else {
            self.map = Vec::new();
        }
    }
}

impl Gc<Shape> {
    /// The slot and flags of a property.
    pub fn find(&self, k: Key) -> Option<(usize, u8)> {
        if self.table.is_none() {
            if self.count <= 8 {
                // Few enough to walk back through how the shape came about.
                let mut s = *self;
                while s.count > 0 {
                    if s.key == k {
                        return Some((s.count as usize - 1, s.flags));
                    }
                    s = s.parent?;
                }
                return None;
            }
            let t = Table::of(self.list());
            let mut me = *self;
            me.table = Some(Box::new(t));
        }
        let t = self.table.as_ref()?;
        let i = t.find(k)?;
        Some((i, t.entries[i].1))
    }

    /// All properties in the order they were added; deleted ones have no key.
    pub fn list(&self) -> Vec<(Key, u8)> {
        if let Some(t) = &self.table {
            return t.entries.clone();
        }
        let mut out = vec![(Key::NONE, 0); self.count as usize];
        let mut s = *self;
        while s.count > 0 {
            if let Some(t) = &s.table {
                out[..s.count as usize].copy_from_slice(&t.entries);
                break;
            }
            out[s.count as usize - 1] = (s.key, s.flags);
            match s.parent {
                Some(p) => s = p,
                None => break,
            }
        }
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Class {
    Object,
    Array,
    Function,
    Error,
    Boolean,
    Number,
    String,
    Symbol,
    BigInt,
    Date,
    RegExp,
    Arguments,
    Map,
    Set,
    WeakMap,
    WeakSet,
    WeakRef,
    Finalization,
    Promise,
    Generator,
    AsyncGenerator,
    Iterator,
    Proxy,
    ArrayBuffer,
    SharedArrayBuffer,
    Typed,
    DataView,
    Namespace,
    ForIn,
    Temporal,
    Host,
}

pub const EXTENSIBLE: u16 = 1;
/// Some object has this one as its prototype.
pub const IS_PROTO: u16 = 2;
pub const CALLABLE: u16 = 4;
pub const CONSTRUCTOR: u16 = 8;
/// Gets and sets of properties do not go by the shape alone.
pub const EXOTIC: u16 = 16;
/// Indexed properties are in the shape, not in `elems`.
pub const SPARSE: u16 = 32;
/// The elements cannot be removed, or neither removed nor written.
pub const SEALED: u16 = 64;
pub const FROZEN: u16 = 128;
/// The length of the array cannot change.
pub const FIXED: u16 = 256;
/// A class constructor: throws when called without `new`.
pub const CLASS_CTOR: u16 = 512;
/// `document.all`: an object that says it is undefined.
pub const MASQUERADES: u16 = 1024;
/// The `prototype` of the function has not been asked for and does not exist yet.
pub const LAZY_PROTO: u16 = 2048;
/// The constructor of a derived class: `this` comes from `super()`.
pub const DERIVED: u16 = 4096;

/// How many properties fit in the object itself.
pub const INLINE: usize = 4;

#[repr(C)]
pub struct Obj {
    pub mark: u8,
    pub class: Class,
    pub flags: u16,
    /// The `length` of an array.
    pub len: u32,
    pub shape: Gc<Shape>,
    /// At `inline`, or at an allocation of `cap` when that is too small.
    pub slots: *mut Value,
    pub cap: u32,
    pub inline: [Value; INLINE],
    /// Properties 0, 1, 2 and so on, holes included.
    pub elems: Vec<Value>,
    pub data: Data,
}

impl Obj {
    #[inline(always)]
    pub fn slot(&self, i: usize) -> Value {
        debug_assert!(i < self.cap as usize);
        unsafe { *self.slots.add(i) }
    }
    #[inline(always)]
    pub fn set_slot(&mut self, i: usize, v: Value) {
        debug_assert!(i < self.cap as usize);
        unsafe { *self.slots.add(i) = v }
    }
    /// Make room for a slot.
    pub fn reserve(&mut self, i: usize) {
        if i < self.cap as usize {
            return;
        }
        let cap = (self.cap as usize * 2).max(i + 1);
        let mut v: Vec<Value> = Vec::with_capacity(cap);
        unsafe {
            std::ptr::copy_nonoverlapping(self.slots, v.as_mut_ptr(), self.cap as usize);
            for j in self.cap as usize..cap {
                v.as_mut_ptr().add(j).write(UNDEFINED);
            }
        }
        let cap = v.capacity().min(cap);
        self.free_slots();
        self.slots = v.as_mut_ptr();
        self.cap = cap as u32;
        std::mem::forget(v);
    }
    fn free_slots(&mut self) {
        if self.cap as usize > INLINE {
            unsafe { drop(Vec::from_raw_parts(self.slots, 0, self.cap as usize)) }
        }
    }
    #[inline(always)]
    pub fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }
    #[inline(always)]
    pub fn proto(&self) -> Option<Gc<Obj>> {
        self.shape.proto
    }
}

impl Drop for Obj {
    fn drop(&mut self) {
        self.free_slots();
    }
}

/// What an object is besides its properties. Laid out as in C, since machine code looks in here.
#[repr(u8)]
pub enum Data {
    None,
    Func(Box<Closure>) = Data::FUNC,
    Native(Box<Native>),
    Bound(Box<Bound>),
    /// The value in a wrapper object, or whatever one value an object is about.
    Prim(Value),
    Date(f64),
    Regex(Box<crate::builtins::regexp::RegexData>),
    Map(Box<crate::builtins::collections::MapData>),
    Weak(Box<crate::builtins::collections::WeakData>),
    Promise(Box<crate::builtins::promise::PromiseData>),
    Gen(Box<crate::interp::Suspended>),
    /// Target and handler; both null once revoked.
    Proxy(Box<(Value, Value)>),
    Buffer(Box<crate::builtins::typed::BufferData>) = Data::BUFFER,
    Typed(Box<crate::builtins::typed::TypedData>),
    Iter(Box<crate::builtins::iterator::IterData>),
    ForIn(Box<(Vec<Key>, usize, Gc<Obj>)>),
    /// Parameters that go with the elements of `arguments`: the scope, and the variable for each.
    Args(Box<(Gc<Env>, Vec<u32>)>),
    Namespace(Box<crate::module::Namespace>),
    Temporal(Box<crate::builtins::temporal::Temporal>),
    Host(Box<dyn std::any::Any>),
}

impl Data {
    pub const FUNC: u8 = 1;
    pub const BUFFER: u8 = 12;
}

/// A function written in JavaScript.
pub struct Closure {
    pub code: Rc<Code>,
    pub env: Value,
    pub realm: Gc<Realm>,
    /// The object whose prototype `super` looks in.
    pub home: Value,
    /// Of a class: the function that sets up the fields of a new object.
    pub fields: Value,
    /// The shape of objects that `new` makes with it, once there were some.
    pub made: Option<Gc<Shape>>,
}

pub type NativeFn = fn(&mut Vm, Value, Args) -> Res;

/// A function written in Rust.
pub struct Native {
    pub f: NativeFn,
    pub realm: Gc<Realm>,
    /// What the function was made with.
    pub data: Vec<Value>,
    /// A Rust closure instead of `f`.
    pub host: Option<Rc<dyn Fn(&mut Vm, Value, Args) -> Res>>,
}

pub struct Bound {
    pub target: Gc<Obj>,
    pub this: Value,
    pub args: Vec<Value>,
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.is_num() {
            return write!(f, "{}", self.as_num());
        }
        if self.is_str() {
            return write!(f, "{:?}", self.as_str().to_string());
        }
        let name = if self.is_obj() { "object" } else if self.is_undef() { "undefined" } else if self.is_null() { "null" } else if self.is_bool() { ["false", "true"][(*self == TRUE) as usize] } else { "value" };
        f.write_str(name)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::bool(b)
    }
}
impl From<i32> for Value {
    fn from(i: i32) -> Value {
        Value::int(i)
    }
}
impl From<u32> for Value {
    fn from(i: u32) -> Value {
        Value::num(i as f64)
    }
}
impl From<f64> for Value {
    fn from(f: f64) -> Value {
        Value::num(f)
    }
}

/// The arguments of a call, where they lie on the stack of the machine.
#[derive(Clone, Copy)]
pub struct Args {
    pub at: *const Value,
    pub n: usize,
}

impl Args {
    #[inline(always)]
    pub fn get(&self, i: usize) -> Value {
        if i < self.n { unsafe { *self.at.add(i) } } else { UNDEFINED }
    }
    pub fn from(&self, i: usize) -> &[Value] {
        &self.all()[i.min(self.n)..]
    }
    pub fn all(&self) -> &[Value] {
        if self.n == 0 { &[] } else { unsafe { std::slice::from_raw_parts(self.at, self.n) } }
    }
    pub fn of(v: &[Value]) -> Args {
        Args { at: v.as_ptr(), n: v.len() }
    }
}

macro_rules! data_of {
    ($get:ident, $var:ident, $t:ty) => {
        #[inline]
        pub fn $get(&self) -> Option<&'static mut $t> {
            // The cell stays where it is; callers do not keep this beyond the object.
            match unsafe { &mut (*self.0).data } {
                Data::$var(b) => Some(unsafe { &mut *(&mut **b as *mut $t) }),
                _ => None,
            }
        }
    };
}

impl Gc<Obj> {
    data_of!(closure, Func, Closure);
    data_of!(native, Native, Native);
    data_of!(bound, Bound, Bound);
    data_of!(regex, Regex, crate::builtins::regexp::RegexData);
    data_of!(map, Map, crate::builtins::collections::MapData);
    data_of!(weak, Weak, crate::builtins::collections::WeakData);
    data_of!(promise, Promise, crate::builtins::promise::PromiseData);
    data_of!(gener, Gen, crate::interp::Suspended);
    data_of!(proxy, Proxy, (Value, Value));
    data_of!(buffer, Buffer, crate::builtins::typed::BufferData);
    data_of!(typed, Typed, crate::builtins::typed::TypedData);
    data_of!(iter, Iter, crate::builtins::iterator::IterData);
    data_of!(for_in, ForIn, (Vec<Key>, usize, Gc<Obj>));
    data_of!(args, Args, (Gc<Env>, Vec<u32>));
    data_of!(namespace, Namespace, crate::module::Namespace);

    pub fn host<T: 'static>(&self) -> Option<&'static mut T> {
        match unsafe { &mut (*self.0).data } {
            Data::Host(b) => b.downcast_mut::<T>().map(|t| unsafe { &mut *(t as *mut T) }),
            _ => None,
        }
    }
    pub fn prim(&self) -> Option<Value> {
        match self.data {
            Data::Prim(v) => Some(v),
            _ => None,
        }
    }
}
