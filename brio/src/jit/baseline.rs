//! Bytecode to machine code in one pass, an instruction at a time.
//!
//! The quick way of each instruction comes first; what is less usual is written after the code of
//! the whole function (`cold`), out of the way. Registers named T hold nothing from one
//! instruction to the next.

use super::arch::*;
use super::mem::{Piece, Region};
use super::{Cond, FCond, Jit, Label, Native, runtime};
use crate::atoms::{Core, a};
use crate::builtins::typed::{BufferData, Kind, TypedData};
use crate::code::*;
use crate::heap::Heap;
use crate::realm::Realm;
use crate::value::*;
use crate::vm::{DEPTH, Frame, NEW, Vm};
use std::mem::offset_of;
use std::rc::Rc;

type Mem = super::Mem<Reg>;

// What `enter` gives back.
pub const ON: u64 = 0;
pub const THROW: u64 = 1;
pub const RETURN: u64 = 2;
pub const RESULT: u64 = 3;

const INT: u64 = (KIND_INT as u64) << 48;
const OBJ: u64 = (KIND_OBJ as u64) << 48;
/// The upper halves of small integers, and of undefined, null, the booleans and holes.
const INT_HI: i32 = (INT >> 32) as i32;
const MISC_HI: i32 = (UNDEFINED.0 >> 32) as i32;
const STR: i32 = 0xfffc;
/// What `Value::double` makes of all that is not a number.
const NAN: u64 = 0x7ff8 << 48;

// Where the fields are that code reads and writes. Rust lays out most of them as it likes, and says
// where with `offset_of`; of its own types (`Vec`, `Option`) it does not, so `Inside` looks.
macro_rules! at {
    ($($name:ident = $t:ty, $f:ident;)*) => { $(const $name: i32 = offset_of!($t, $f) as i32;)* };
}
at! {
    OBJ_CLASS = Obj, class;
    OBJ_FLAGS = Obj, flags;
    OBJ_LEN = Obj, len;
    OBJ_SHAPE = Obj, shape;
    OBJ_SLOTS = Obj, slots;
    OBJ_CAP = Obj, cap;
    OBJ_ELEMS = Obj, elems;
    OBJ_DATA = Obj, data;
    STR_LEN = Str, len;
    ENV_PARENT = Env, parent;
    ENV_SLOTS = Env, slots;
    SITE_KIND = Site, kind;
    SITE_SLOT = Site, slot;
    SITE_EPOCH = Site, epoch;
    SITE_SHAPE = Site, shape;
    SITE_HOLDER = Site, holder;
    SITE_NEXT = Site, next;
    VM_LIMIT = Vm, limit;
    VM_TOP = Vm, top;
    VM_REALM = Vm, realm;
    VM_EPOCH = Vm, epoch;
    VM_FUEL = Vm, fuel;
    FRAME_FUNC = Frame, func;
    FRAME_CODE = Frame, code;
    FRAME_BODY = Frame, body;
    FRAME_IP = Frame, ip;
    FRAME_REGS = Frame, regs;
    FRAME_ENV = Frame, env;
    FRAME_NEW_TARGET = Frame, new_target;
    FRAME_REALM = Frame, realm;
    FRAME_FLAGS = Frame, flags;
    FRAME_ARGS = Frame, args;
    FRAME_CORO = Frame, coro;
    FRAME_NATIVE = Frame, native;
    REALM_GLOBAL = Realm, global;
    REALM_LEX = Realm, lex;
    REALM_THIS = Realm, this;
    TYPED_BUFFER = TypedData, buffer;
    TYPED_KIND = TypedData, kind;
    TYPED_OFFSET = TypedData, offset;
    TYPED_LEN = TypedData, len;
    BUFFER_BYTES = BufferData, bytes;
    BUFFER_DETACHED = BufferData, detached;
}
const VM_SINCE: i32 = (offset_of!(Vm, core) + offset_of!(Core, heap) + offset_of!(Heap, since)) as i32;
const VM_MOST: i32 = (offset_of!(Vm, core) + offset_of!(Core, heap) + offset_of!(Heap, limit)) as i32;
const VM_VALUE: i32 = (offset_of!(Vm, jit) + offset_of!(Jit, value)) as i32;
const VM_FRAME: i32 = (offset_of!(Vm, jit) + offset_of!(Jit, frame)) as i32;
const FRAME: i32 = size_of::<Frame>() as i32;
/// In `Data`, which is laid out as in C: the kind first, and what goes with it at the next place
/// for something of 8 bytes.
const DATA_BOX: i32 = OBJ_DATA + 8;

/// Where Rust puts the parts of its own types.
#[derive(Clone, Copy)]
struct Inside {
    /// The pointer and the length of a `Vec`.
    values: (i32, i32),
    bytes: (i32, i32),
    /// The length of `Vm::frames`.
    frames: i32,
    /// From what an `Rc` holds to what it is about.
    rc: i32,
    /// Of `Option<usize>`: whether it is there, and the number.
    maybe: (i32, i32),
    /// Of `Option<Gc<Obj>>`: whether it is there.
    coro: i32,
    /// Of `Option<Box<[Value]>>`: what is null if it is not there.
    args: i32,
}

impl Inside {
    fn look() -> Option<Inside> {
        fn list<T>() -> Option<(i32, i32)> {
            let mut v: Vec<T> = Vec::with_capacity(5);
            if v.capacity() != 5 || size_of::<Vec<T>>() != 24 {
                return None;
            }
            // SAFETY: the elements that are not there are never looked at, and the length is put right
            // before anybody could. A `Vec` is three words, all of them set.
            let words: [usize; 3] = unsafe {
                v.set_len(2);
                let w = std::ptr::read(&v as *const Vec<T> as *const [usize; 3]);
                v.set_len(0);
                w
            };
            let find = |x: usize| words.iter().position(|&w| w == x).map(|i| i as i32 * 8);
            Some((find(v.as_ptr() as usize)?, find(2)?))
        }
        let rc = Rc::new(std::cell::Cell::new(std::ptr::null::<u8>()));
        if align_of::<Code>() != align_of_val(&*rc) || size_of::<Option<usize>>() != 16 || size_of::<Option<Gc<Obj>>>() != 16 || size_of::<Option<Box<[Value]>>>() != 16 {
            return None;
        }
        // SAFETY: an `Rc` is a pointer; the options are two words, both set if they are there.
        let (inner, maybe, gc, list_) = unsafe {
            let args: std::mem::ManuallyDrop<Option<Box<[Value]>>> = std::mem::ManuallyDrop::new(Some(vec![UNDEFINED; 3].into()));
            let words = std::ptr::read(&*args as *const _ as *const [usize; 2]);
            drop(std::mem::ManuallyDrop::into_inner(args));
            (
                std::ptr::read(&rc as *const _ as *const usize),
                std::mem::transmute::<Option<usize>, [usize; 2]>(Some(77)),
                std::mem::transmute::<Option<Gc<Obj>>, [usize; 2]>(Some(Gc(0x7770 as *mut Obj))),
                words,
            )
        };
        let n = maybe.iter().position(|&w| w == 77)?;
        let g = gc.iter().position(|&w| w == 0x7770)?;
        let len = list_.iter().position(|&w| w == 3)?;
        if maybe[1 - n] != 1 || gc[1 - g] != 1 {
            return None;
        }
        Some(Inside {
            values: list::<Value>()?,
            bytes: list::<u8>()?,
            frames: offset_of!(Vm, frames) as i32 + list::<Frame>()?.1,
            rc: (Rc::as_ptr(&rc) as usize - inner) as i32,
            maybe: ((1 - n) as i32 * 8, n as i32 * 8),
            coro: (1 - g) as i32 * 8,
            args: (1 - len) as i32 * 8,
        })
    }
}

/// Where the code is that all functions use, counted from the start of the region.
pub struct Stubs {
    inside: Inside,
    base: *const u8,
    pub enter: u32,
    /// Back to Rust: the interpreter goes on, or with the result of a call; something was thrown; the
    /// frame returns.
    pub on: u32,
    pub result: u32,
    pub throw: u32,
    ret: u32,
    /// Functions in Rust, called with the instruction in ARG.
    one: u32,
    make: u32,
    compare: u32,
    turn: u32,
    collect: u32,
    get_prop: u32,
    set_prop: u32,
    get_elem: u32,
    set_elem: u32,
    add: u32,
    call: u32,
    new: u32,
    /// The function called did not want to be: ask Rust.
    refused: u32,
    typed_get: u32,
    typed_set: u32,
    derived: u32,
}

impl Stubs {
    pub fn at(&self, off: u32) -> *const u8 {
        self.base.wrapping_add(off as usize)
    }
}

/// Write the code that all functions use.
pub fn stubs(region: &Rc<Region>) -> Option<(Piece, Stubs)> {
    let inside = Inside::look()?;
    let mut a = Asm::new();
    let mut s = Stubs {
        inside,
        base: region.base(),
        enter: 0,
        on: 0,
        result: 0,
        throw: 0,
        ret: 0,
        one: 0,
        make: 0,
        compare: 0,
        turn: 0,
        collect: 0,
        get_prop: 0,
        set_prop: 0,
        get_elem: 0,
        set_elem: 0,
        add: 0,
        call: 0,
        new: 0,
        refused: 0,
        typed_get: 0,
        typed_set: 0,
        derived: 0,
    };
    let here = |a: &mut Asm| {
        while a.code.len() % 16 != 0 {
            a.code.push(if cfg!(target_arch = "x86_64") { 0xcc } else { 0 });
        }
        a.code.len() as u32
    };
    s.enter = here(&mut a);
    a.enter(INT, OBJ, |a| {
        a.ld(FP, Mem::at(VM, VM_FRAME));
        a.ld(REGS, Mem::at(FP, FRAME_REGS));
    });
    s.on = here(&mut a);
    a.movi(T0, ON);
    a.leave();
    s.result = here(&mut a);
    a.st(T0, Mem::at(VM, VM_VALUE));
    a.movi(T0, RESULT);
    a.leave();
    s.ret = here(&mut a);
    a.st(T0, Mem::at(VM, VM_VALUE));
    a.movi(T0, RETURN);
    a.leave();
    s.throw = here(&mut a);
    a.movi(T0, THROW);
    a.leave();
    let throw = s.throw;
    // SAFETY of all functions in `runtime`: the machine and an instruction of the function on top,
    // which is what code passes to these.
    let rust = |a: &mut Asm, f: unsafe extern "C" fn(*mut Vm, *const Op) -> u64| {
        let at = here(a);
        a.call_rust(f as usize, true);
        let bad = a.label();
        a.cmp32i(T0, 2);
        a.jcc(Cond::AboveEq, bad);
        a.go_back();
        a.bind(bad);
        a.forget();
        a.jmp_far(throw);
        at
    };
    s.one = rust(&mut a, runtime::one);
    s.make = rust(&mut a, runtime::make);
    s.compare = rust(&mut a, runtime::compare);
    s.turn = rust(&mut a, runtime::turn);
    s.collect = rust(&mut a, runtime::collect);
    s.get_prop = rust(&mut a, runtime::get_prop);
    s.set_prop = rust(&mut a, runtime::set_prop);
    s.get_elem = rust(&mut a, runtime::get_elem);
    s.set_elem = rust(&mut a, runtime::set_elem);
    s.add = rust(&mut a, runtime::add);
    s.derived = rust(&mut a, runtime::derived);
    // Calls: these give an address to go on at, with the frame in the machine.
    let go = |a: &mut Asm, f: unsafe extern "C" fn(*mut Vm, *const Op) -> *const u8| {
        a.call_rust(f as usize, false);
        a.mov(T1, T0);
        a.ld(T0, Mem::at(VM, VM_VALUE));
        a.ld(FP, Mem::at(VM, VM_FRAME));
        a.ld(REGS, Mem::at(FP, FRAME_REGS));
        a.jmpr(T1);
    };
    s.refused = here(&mut a);
    a.ld(ARG, Mem::at(FP, FRAME_IP));
    a.addi(ARG, -(size_of::<Op>() as i32));
    s.call = a.code.len() as u32;
    go(&mut a, runtime::call);
    s.new = here(&mut a);
    go(&mut a, runtime::new);
    s.typed_get = here(&mut a);
    typed(&mut a, &inside, false);
    s.typed_set = here(&mut a);
    typed(&mut a, &inside, true);
    let len = a.code.len();
    let piece = region.put(len, |at| a.finish(at))?;
    // Everything above took the first place for the start of the region.
    (piece.start() == region.base()).then_some((piece, s))
}

/// An element of a typed array: T0 is the object, T1 the index (32 bits, the rest clear), T2 the
/// value to write. The element comes back in T0. T1 is then 0, or else nothing was done and
/// Rust has to be asked.
fn typed(a: &mut Asm, inside: &Inside, set: bool) {
    let no = a.label();
    a.cmp8mi(Mem::at(T0, OBJ_CLASS), Class::Typed as u8);
    a.jcc(Cond::Ne, no);
    a.ld(T3, Mem::at(T0, DATA_BOX));
    a.ld(T4, Mem::at(T3, TYPED_BUFFER));
    a.cmp8mi(Mem::at(T4, OBJ_DATA), Data::BUFFER);
    a.jcc(Cond::Ne, no);
    a.ld(T4, Mem::at(T4, DATA_BOX));
    a.cmp8mi(Mem::at(T4, BUFFER_DETACHED), 0);
    a.jcc(Cond::Ne, no);
    // A view that goes with the length of its buffer is left to Rust.
    a.cmpmi(Mem::at(T3, TYPED_LEN + inside.maybe.0), 0);
    a.jcc(Cond::Eq, no);
    a.ld(T5, Mem::at(T3, TYPED_LEN + inside.maybe.1));
    a.cmp(T1, T5);
    a.jcc(Cond::AboveEq, no);
    a.ld8(T0, Mem::at(T3, TYPED_KIND));
    let kinds = [(Kind::U8, 0), (Kind::I32, 2), (Kind::F64, 3), (Kind::F32, 2), (Kind::U16, 1), (Kind::I16, 1), (Kind::I8, 0), (Kind::U32, 2), (Kind::U8C, 0)];
    for (kind, scale) in kinds {
        let other = a.label();
        a.cmp32i(T0, kind as i32);
        a.jcc(Cond::Ne, other);
        // Does all of the view lie in the buffer? Nothing here is large enough to overflow: they
        // are sizes of what fits into memory.
        a.ld(T0, Mem::at(T3, TYPED_OFFSET));
        a.lea(T5, Mem::ix(T0, T5, scale, 0));
        a.cmpm(T5, Mem::at(T4, BUFFER_BYTES + inside.bytes.1));
        a.jcc(Cond::Above, no);
        a.ld(T4, Mem::at(T4, BUFFER_BYTES + inside.bytes.0));
        a.add(T4, T0);
        let m = Mem::ix(T4, T1, scale, 0);
        if set {
            store_element(a, kind, m, no);
        } else {
            load_element(a, kind, m);
        }
        a.movi(T1, 0);
        a.go_back();
        a.bind(other);
    }
    a.bind(no);
    a.movi(T1, 1);
    a.go_back();
}

fn load_element(a: &mut Asm, kind: Kind, m: Mem) {
    match kind {
        Kind::U8 | Kind::U8C => a.ld8(T0, m),
        Kind::I8 => a.ld8s(T0, m),
        Kind::U16 => a.ld16(T0, m),
        Kind::I16 => a.ld16s(T0, m),
        Kind::I32 => a.ld32(T0, m),
        Kind::U32 => {
            let (large, done) = (a.label(), a.label());
            a.ld32(T0, m);
            a.cmp32i(T0, 0);
            a.jcc(Cond::Lt, large);
            a.or(T0, TINT);
            a.jmp(done);
            a.bind(large);
            unsigned(a);
            a.bitsf(T0, F0);
            a.bind(done);
            return;
        }
        _ => {
            let done = a.label();
            if kind == Kind::F32 { a.fld32(F0, m) } else { a.fld(F0, m) }
            // Any bits may lie there. Of those that are not numbers only one kind may go on.
            let nan = a.label();
            a.fnan(F0, nan);
            a.bitsf(T0, F0);
            a.jmp(done);
            a.bind(nan);
            a.movi(T0, NAN);
            a.bind(done);
            return;
        }
    }
    a.or(T0, TINT);
}

/// T0 as a number without a sign, of which the highest bit is set, into F0. Changes T1.
fn unsigned(a: &mut Asm) {
    a.fint(F0, T0);
    a.movi(T1, 4294967296f64.to_bits());
    a.fbits(F1, T1);
    a.fadd(F0, F1);
}

fn store_element(a: &mut Asm, kind: Kind, m: Mem, no: Label) {
    let float = matches!(kind, Kind::F32 | Kind::F64);
    let (whole, store) = (a.label(), a.label());
    a.mov(T0, T2);
    a.shri(T0, 32);
    a.cmp32i(T0, INT_HI);
    a.jcc(Cond::Eq, whole);
    a.cmp(T2, TINT);
    a.jcc(Cond::AboveEq, no);
    a.fbits(F0, T2);
    match kind {
        Kind::U8C => a.jmp(no),
        _ if float => {}
        _ => a.wrap(T2, F0, no),
    }
    a.jmp(store);
    a.bind(whole);
    if float {
        a.fint(F0, T2);
    }
    if kind == Kind::U8C {
        let (low, high) = (a.label(), a.label());
        a.cmp32i(T2, 0);
        a.jcc(Cond::Ge, low);
        a.movi(T2, 0);
        a.bind(low);
        a.cmp32i(T2, 255);
        a.jcc(Cond::Le, high);
        a.movi(T2, 255);
        a.bind(high);
    }
    a.bind(store);
    match kind {
        Kind::U8 | Kind::I8 | Kind::U8C => a.st8(T2, m),
        Kind::U16 | Kind::I16 => a.st16(T2, m),
        Kind::U32 | Kind::I32 => a.st32(T2, m),
        Kind::F32 => a.fst32(F0, m),
        _ => a.fst(F0, m),
    }
}

/// Is this a function that code can be made for?
pub fn can(code: &Code, body: &Body) -> bool {
    !code.is_async && !code.is_gen && body.ops.len() <= super::LONGEST && !body.ops.iter().any(|op| {
        matches!(
            op,
            Op::GenStart | Op::Yield(..) | Op::Await(..) | Op::StarCall(..) | Op::StarYield(..) | Op::StarResult(..) | Op::AsyncIter(..) | Op::AsyncClose(..) | Op::Eval(..) | Op::HasName(..) | Op::DelName(..)
        )
    })
}

type Later = Box<dyn FnOnce(&mut Baseline)>;

struct Baseline<'a> {
    a: Asm,
    code: &'a Code,
    body: &'a Body,
    stubs: &'a Stubs,
    inside: Inside,
    labels: Vec<Label>,
    cold: Vec<Later>,
    /// The number of the instruction being written.
    i: usize,
}

/// The second operand of an instruction.
#[derive(Clone, Copy)]
enum Right {
    In(R),
    Int(i32),
}
use Right::*;

fn r(i: R) -> Mem {
    Mem::at(REGS, i as i32 * 8)
}
/// The upper half of a register of the frame, which tells whether it is a small integer.
fn hi(i: R) -> Mem {
    Mem::at(REGS, i as i32 * 8 + 4)
}

/// Make code of a function. Gives it, and where calls from other machine code enter it, if they may.
pub fn compile(code: &Code, body: &Body, region: &Rc<Region>, stubs: &Stubs) -> Option<(Native, *const u8)> {
    let mut b = Baseline { a: Asm::new(), code, body, stubs, inside: stubs.inside, labels: Vec::new(), cold: Vec::new(), i: 0 };
    b.labels = (0..=body.ops.len()).map(|_| b.a.label()).collect();
    let entered = body.quick && !matches!(code.func.kind, crate::ast::FuncKind::Ctor | crate::ast::FuncKind::DerivedCtor);
    if entered {
        b.entry();
    }
    for (i, &op) in body.ops.iter().enumerate() {
        b.i = i;
        b.a.bind(b.labels[i]);
        b.op(op);
    }
    // No function ends without a return, so nothing comes here.
    b.a.bind(b.labels[body.ops.len()]);
    b.a.jmp_far(stubs.on);
    while !b.cold.is_empty() {
        for c in std::mem::take(&mut b.cold) {
            c(&mut b);
        }
    }
    let Baseline { a, labels, .. } = b;
    if a.code.len() >= LARGEST {
        return None;
    }
    let places = labels.iter().map(|&l| a.place(l)).collect();
    let piece = region.put(a.code.len(), |at| a.finish(at))?;
    let entry = if entered { piece.start() } else { std::ptr::null() };
    Some((Native { piece, places }, entry))
}

impl Baseline<'_> {
    /// Write this after everything else.
    fn later(&mut self, f: impl FnOnce(&mut Baseline) + 'static) {
        let i = self.i;
        self.cold.push(Box::new(move |b| {
            b.i = i;
            f(b)
        }));
    }
    fn next(&self) -> Label {
        self.labels[self.i + 1]
    }
    /// Where a jump of this instruction goes.
    fn target(&self, by: i32) -> Label {
        self.labels[(self.i as i32 + 1 + by) as usize]
    }
    fn ip(&self) -> u64 {
        &self.body.ops[self.i] as *const Op as u64
    }
    fn site(&self, s: u16) -> (*const Site, Site) {
        // SAFETY: nobody else looks at the sites while this reads one.
        let list = unsafe { &*self.body.sites.get() };
        (&list[s as usize], list[s as usize])
    }

    /// Call a function in Rust for this instruction, one of those that come back.
    fn rust(&mut self, stub: u32) {
        let ip = self.ip();
        self.a.movi(ARG, ip);
        self.a.call_far(stub);
    }
    /// A place that has Rust see to this instruction and then goes on with the next.
    fn slow(&mut self, stub: u32) -> Label {
        let l = self.a.label();
        self.later(move |b| {
            b.a.bind(l);
            b.rust(stub);
            let next = b.next();
            b.a.jmp(next);
        });
        l
    }
    /// Who decides a comparison that is not decided here.
    fn asks(&self) -> u32 {
        match self.body.ops[self.i] {
            Op::SEq(..) | Op::SNe(..) | Op::Eq(..) | Op::Ne(..) | Op::JSEq(..) | Op::JSNe(..) | Op::JEq(..) | Op::JNe(..) | Op::LSNe(..) | Op::LNe(..) => self.stubs.compare,
            _ => self.stubs.one,
        }
    }
    /// The same for an instruction that may jump: Rust tells whether it does.
    fn slow_jump(&mut self, target: Label) -> Label {
        let l = self.a.label();
        self.later(move |b| {
            b.a.bind(l);
            b.rust(b.asks());
            b.a.cmp32i(T0, 0);
            b.a.jcc(Cond::Ne, target);
            let next = b.next();
            b.a.jmp(next);
        });
        l
    }

    // Values.

    fn set(&mut self, d: R, v: Value) {
        self.a.sti(v.0, r(d));
    }
    /// The whole number of 32 bits in a T, of which the rest is clear.
    fn set_int(&mut self, d: R, t: Reg) {
        self.a.or(t, TINT);
        self.a.st(t, r(d));
    }
    /// A result with a fraction, or not a number.
    fn set_float(&mut self, d: R, f: FReg) {
        let nan = self.a.label();
        self.a.fnan(f, nan);
        self.a.fst(f, r(d));
        let next = self.next();
        self.later(move |b| {
            b.a.bind(nan);
            b.a.sti(NAN, r(d));
            b.a.jmp(next);
        });
    }
    fn is_int(&mut self, x: R, not: Label) {
        self.a.cmp32mi(hi(x), INT_HI);
        self.a.jcc(Cond::Ne, not);
    }
    /// The object that a register holds, as a pointer in `t`. Changes T5.
    fn object(&mut self, t: Reg, x: R, not: Label) {
        self.a.ld(t, r(x));
        self.a.xor(t, TOBJ);
        self.a.upper(t, T5, not);
    }
    /// The pointer of a scope that a value holds.
    fn scope(&mut self, t: Reg) {
        self.a.pointer(t);
    }
    /// A number of any kind as one with a fraction. Changes T0 and T1.
    fn float(&mut self, f: FReg, x: R, not: Label) {
        let (float, done) = (self.a.label(), self.a.label());
        self.a.ld(T0, r(x));
        self.a.cmp(T0, TINT);
        self.a.jcc(Cond::Below, float);
        self.a.mov(T1, T0);
        self.a.shri(T1, 32);
        self.a.cmp32i(T1, INT_HI);
        self.a.jcc(Cond::Ne, not);
        self.a.fint(f, T0);
        self.a.jmp(done);
        self.a.bind(float);
        self.a.fbits(f, T0);
        self.a.bind(done);
    }
    fn float_right(&mut self, f: FReg, y: Right, not: Label) {
        match y {
            In(y) => self.float(f, y, not),
            Int(n) => {
                self.a.movi(T0, (n as f64).to_bits());
                self.a.fbits(f, T0);
            }
        }
    }
    /// A number of any kind as bit operations take it, in `t`. Changes F0.
    fn bits(&mut self, t: Reg, x: Right, not: Label) {
        let x = match x {
            Int(n) => return self.a.movi(t, n as u32 as u64),
            In(x) => x,
        };
        let (whole, done) = (self.a.label(), self.a.label());
        self.a.ld(t, r(x));
        self.a.cmp32mi(hi(x), INT_HI);
        self.a.jcc(Cond::Eq, whole);
        self.a.cmp(t, TINT);
        self.a.jcc(Cond::AboveEq, not);
        self.a.fbits(F0, t);
        self.a.wrap(t, F0, not);
        self.a.jmp(done);
        self.a.bind(whole);
        self.a.mov32(t, t);
        self.a.bind(done);
    }

    // The start of a function, when other machine code calls it.

    /// T0 is the function, T1 its closure, T2 the number of arguments, T3 where the registers of the
    /// call begin. The frame is still that of the caller.
    fn entry(&mut self) {
        let no = self.a.label();
        let frames = self.inside.frames;
        self.a.cmpmi32(Mem::at(VM, frames), DEPTH as i32);
        self.a.jcc(Cond::AboveEq, no);
        self.a.lea(T4, Mem::ix(T3, T2, 3, self.body.nregs as i32 * 8));
        self.a.cmpm(T4, Mem::at(VM, VM_LIMIT));
        self.a.jcc(Cond::Above, no);
        if self.body.coerce_this {
            self.a.ld(T4, Mem::at(T3, 0));
            self.a.shri(T4, 48);
            self.a.cmp32i(T4, KIND_OBJ as i32);
            self.a.jcc(Cond::Ne, no);
        }
        self.later(move |b| {
            b.a.bind(no);
            b.a.jmp_far(b.stubs.refused);
        });
        // Arguments that were not given.
        let np = self.code.nparams as i32;
        if np > 0 {
            let (few, filled) = (self.a.label(), self.a.label());
            self.a.cmp32i(T2, np);
            self.a.jcc(Cond::Lt, few);
            self.a.bind(filled);
            self.later(move |b| {
                b.a.bind(few);
                b.a.movi(T4, UNDEFINED.0);
                let again = b.a.label();
                b.a.bind(again);
                b.a.st(T4, Mem::ix(T3, T2, 3, 8));
                b.a.addi(T2, 1);
                b.a.cmp32i(T2, np);
                b.a.jcc(Cond::Lt, again);
                b.a.jmp(filled);
            });
        }
        // The frame, as `Vm::quick_frame` makes it. Where the result goes is known to the caller.
        self.a.addi(FP, FRAME);
        self.a.mov(REGS, T3);
        self.a.st(T0, Mem::at(FP, FRAME_FUNC));
        self.a.sti(self.code as *const Code as u64, Mem::at(FP, FRAME_CODE));
        self.a.sti(self.body as *const Body as u64, Mem::at(FP, FRAME_BODY));
        self.a.sti(self.body.ops.as_ptr() as u64, Mem::at(FP, FRAME_IP));
        self.a.st(REGS, Mem::at(FP, FRAME_REGS));
        self.a.ld(T4, Mem::at(T1, offset_of!(Closure, env) as i32));
        self.a.st(T4, Mem::at(FP, FRAME_ENV));
        self.a.sti(UNDEFINED.0, Mem::at(FP, FRAME_NEW_TARGET));
        self.a.ld(T4, Mem::at(T1, offset_of!(Closure, realm) as i32));
        self.a.st(T4, Mem::at(FP, FRAME_REALM));
        self.a.st(T4, Mem::at(VM, VM_REALM));
        self.a.sti8(0, Mem::at(FP, FRAME_FLAGS));
        self.a.sti(0, Mem::at(FP, FRAME_ARGS + self.inside.args));
        self.a.sti(0, Mem::at(FP, FRAME_CORO + self.inside.coro));
        self.a.sti(self.stubs.at(self.stubs.result) as u64, Mem::at(FP, FRAME_NATIVE));
        self.a.addm(1, Mem::at(VM, frames));
        self.top();
        self.safepoint(None);
    }
    /// The end of the registers of this function is the end of what is in use.
    fn top(&mut self) {
        self.a.lea(T4, Mem::at(REGS, self.body.nregs as i32 * 8));
        self.a.st(T4, Mem::at(VM, VM_TOP));
    }
    /// Collect garbage if it is time to, before going on here or at a label.
    fn safepoint(&mut self, to: Option<Label>) {
        let (due, on) = (self.a.label(), self.a.label());
        self.a.ld(T4, Mem::at(VM, VM_SINCE));
        self.a.cmpm(T4, Mem::at(VM, VM_MOST));
        self.a.jcc(Cond::Above, due);
        if let Some(to) = to {
            self.a.jmp(to);
        }
        self.a.bind(on);
        self.later(move |b| {
            b.a.bind(due);
            b.rust(b.stubs.collect);
            b.a.jmp(to.unwrap_or(on));
        });
    }

    // Arithmetic.

    /// `+`, `-` and `*`.
    fn math(&mut self, d: R, x: R, y: Right, how: char) {
        let next = self.next();
        let float = self.a.label();
        let slow = self.slow(if how == '+' { self.stubs.add } else { self.stubs.one });
        self.is_int(x, float);
        if let In(y) = y {
            self.is_int(y, float);
        }
        self.a.ld32(T0, r(x));
        match (how, y) {
            ('+', Int(n)) => self.a.add32io(T0, n, float),
            ('-', Int(n)) => self.a.add32io(T0, -n, float),
            (_, y) => {
                match y {
                    In(y) => self.a.ld32(T1, r(y)),
                    Int(n) => self.a.movi(T1, n as u32 as u64),
                }
                match how {
                    '+' => self.a.add32o(T0, T1, float),
                    '-' => self.a.sub32o(T0, T1, float),
                    _ => {
                        self.a.mul32o(T0, T1, float);
                        // Zero has the sign of the two, which a whole number cannot show.
                        let zero = self.a.label();
                        self.a.cmp32i(T0, 0);
                        self.a.jcc(Cond::Eq, zero);
                        self.later(move |b| {
                            b.a.bind(zero);
                            b.a.ld32(T0, r(x));
                            b.a.or32(T0, T1);
                            b.a.cmp32i(T0, 0);
                            b.a.jcc(Cond::Lt, float);
                            b.set(d, Value::int(0));
                            b.a.jmp(next);
                        });
                    }
                }
            }
        }
        self.set_int(d, T0);
        self.later(move |b| {
            b.a.bind(float);
            b.float(F0, x, slow);
            b.float_right(F1, y, slow);
            match how {
                '+' => b.a.fadd(F0, F1),
                '-' => b.a.fsub(F0, F1),
                _ => b.a.fmul(F0, F1),
            }
            b.set_float(d, F0);
            b.a.jmp(next);
        });
    }
    /// One more or less: `d` gets the new value; with `old`, that gets the old one first.
    fn step(&mut self, d: R, x: R, by: i32, old: Option<R>) {
        let slow = self.slow(self.stubs.one);
        self.is_int(x, slow);
        if let Some(o) = old {
            self.a.ld(T1, r(x));
            self.a.mov32(T0, T1);
            self.a.add32io(T0, by, slow);
            self.a.st(T1, r(o));
        } else {
            self.a.ld32(T0, r(x));
            self.a.add32io(T0, by, slow);
        }
        self.set_int(d, T0);
    }
    fn div(&mut self, d: R, x: R, y: R) {
        let (slow, part) = (self.slow(self.stubs.one), self.a.label());
        let next = self.next();
        self.float(F0, x, slow);
        self.float(F1, y, slow);
        self.a.fdiv(F0, F1);
        self.a.whole(T0, F0, part);
        self.set_int(d, T0);
        self.later(move |b| {
            b.a.bind(part);
            b.set_float(d, F0);
            b.a.jmp(next);
        });
    }
    fn rem(&mut self, d: R, x: R, y: R) {
        let slow = self.slow(self.stubs.one);
        self.is_int(x, slow);
        self.is_int(y, slow);
        self.a.ld32(T0, r(x));
        self.a.cmp32i(T0, 0);
        self.a.jcc(Cond::Lt, slow);
        self.a.ld32(T1, r(y));
        self.a.cmp32i(T1, 0);
        self.a.jcc(Cond::Le, slow);
        self.a.rem32(T1);
        self.set_int(d, T0);
    }
    /// Operations on bits: T0 gets the left operand, and `f` does the rest with T1.
    fn bit(&mut self, d: R, x: R, y: Right, f: fn(&mut Asm, Right)) {
        let slow = self.slow(self.stubs.one);
        let (hard, do_it) = (self.a.label(), self.a.label());
        self.is_int(x, hard);
        self.a.ld32(T0, r(x));
        if let In(y) = y {
            self.is_int(y, hard);
            self.a.ld32(T1, r(y));
        }
        self.a.bind(do_it);
        f(&mut self.a, y);
        self.set_int(d, T0);
        self.later(move |b| {
            b.a.bind(hard);
            if let In(_) = y {
                b.bits(T1, y, slow);
            }
            b.bits(T0, In(x), slow);
            b.a.jmp(do_it);
        });
    }
    fn ushr(&mut self, d: R, x: R, y: Right) {
        let slow = self.slow(self.stubs.one);
        let (hard, do_it, large) = (self.a.label(), self.a.label(), self.a.label());
        let next = self.next();
        self.is_int(x, hard);
        self.a.ld32(T0, r(x));
        if let In(y) = y {
            self.is_int(y, hard);
            self.a.ld32(T1, r(y));
        }
        self.a.bind(do_it);
        match y {
            In(_) => self.a.shr32(T0, T1),
            Int(n) => self.a.shr32i(T0, n as u8 & 31),
        }
        self.a.cmp32i(T0, 0);
        self.a.jcc(Cond::Lt, large);
        self.set_int(d, T0);
        self.later(move |b| {
            b.a.bind(hard);
            if let In(_) = y {
                b.bits(T1, y, slow);
            }
            b.bits(T0, In(x), slow);
            b.a.jmp(do_it);
            b.a.bind(large);
            unsigned(&mut b.a);
            b.a.fst(F0, r(d));
            b.a.jmp(next);
        });
    }
    fn neg(&mut self, d: R, x: R) {
        let (slow, float) = (self.slow(self.stubs.one), self.a.label());
        let next = self.next();
        self.is_int(x, float);
        self.a.ld32(T0, r(x));
        // Zero and the least number have no opposite among whole numbers.
        self.a.test32i(T0, i32::MAX);
        self.a.jcc(Cond::Eq, float);
        self.a.neg32(T0);
        self.set_int(d, T0);
        self.later(move |b| {
            b.a.bind(float);
            b.float(F1, x, slow);
            b.a.movi(T0, (-0.0f64).to_bits());
            b.a.fbits(F0, T0);
            b.a.fsub(F0, F1);
            b.set_float(d, F0);
            b.a.jmp(next);
        });
    }

    // Conditions. Each of these jumps to `yes` if it holds and else goes on right after it.

    /// `<` and its like; with `not`, whether that does not hold.
    fn less(&mut self, x: R, y: Right, c: Cond, not: bool, yes: Label, slow: Label) {
        let (float, on) = (self.a.label(), self.a.label());
        self.is_int(x, float);
        if let In(y) = y {
            self.is_int(y, float);
        }
        self.a.ld32(T0, r(x));
        match y {
            In(y) => self.a.cmp32m(T0, r(y)),
            Int(n) => self.a.cmp32i(T0, n),
        }
        let (whole, part) = match (c, not) {
            (Cond::Lt, false) => (Cond::Lt, FCond::Lt),
            (Cond::Le, false) => (Cond::Le, FCond::Le),
            (Cond::Gt, false) => (Cond::Gt, FCond::Gt),
            (Cond::Ge, false) => (Cond::Ge, FCond::Ge),
            (Cond::Lt, true) => (Cond::Ge, FCond::NLt),
            (Cond::Le, true) => (Cond::Gt, FCond::NLe),
            (Cond::Gt, true) => (Cond::Le, FCond::NGt),
            _ => (Cond::Lt, FCond::NGe),
        };
        self.a.jcc(whole, yes);
        self.a.bind(on);
        self.later(move |b| {
            b.a.bind(float);
            b.float(F0, x, slow);
            b.float_right(F1, y, slow);
            b.a.fbr(part, F0, F1, yes);
            b.a.jmp(on);
        });
    }
    /// `===` and `!==`, and with `loose` what `==` and `!=` can decide as quickly.
    fn same(&mut self, x: R, y: Right, loose: bool, not: bool, yes: Label, slow: Label) {
        let (hard, on) = (self.a.label(), self.a.label());
        let (same, other) = if not { (on, yes) } else { (yes, on) };
        let c = if not { Cond::Ne } else { Cond::Eq };
        self.is_int(x, hard);
        self.a.ld32(T0, r(x));
        match y {
            In(y) => {
                self.is_int(y, hard);
                self.a.cmp32m(T0, r(y));
            }
            Int(n) => self.a.cmp32i(T0, n),
        }
        self.a.jcc(c, yes);
        self.a.bind(on);
        self.later(move |b| {
            b.a.bind(hard);
            let number = b.a.label();
            if let In(y) = y {
                let differ = b.a.label();
                b.a.ld(T0, r(x));
                b.a.ld(T1, r(y));
                b.a.cmp(T0, T1);
                b.a.jcc(Cond::Ne, differ);
                // The same bits are the same thing, unless it is not a number.
                b.a.cmp(T0, TINT);
                b.a.jcc(Cond::AboveEq, same);
                b.a.jmp(number);
                b.a.bind(differ);
                b.a.shri(T0, 48);
                b.a.shri(T1, 48);
                if loose {
                    // Two objects differ, unless both say that they are undefined.
                    for t in [T0, T1] {
                        b.a.cmp32i(t, KIND_OBJ as i32);
                        b.a.jcc(Cond::Ne, number);
                    }
                    b.a.ld(T0, r(x));
                    b.a.pointer(T0);
                    b.a.ld16(T0, Mem::at(T0, OBJ_FLAGS));
                    b.a.test32i(T0, MASQUERADES as i32);
                    b.a.jcc(Cond::Eq, other);
                    b.a.jmp(slow);
                } else {
                    // An object, undefined, null and a boolean are only the same as themselves.
                    for t in [T0, T1] {
                        for kind in [KIND_OBJ as i32, MISC_HI as u32 as i32 >> 16 & 0xffff] {
                            b.a.cmp32i(t, kind);
                            b.a.jcc(Cond::Eq, other);
                        }
                    }
                }
            } else {
                // What is no number is not the same as one.
                b.a.ld(T0, r(x));
                b.a.cmp(T0, TINT);
                b.a.jcc(Cond::AboveEq, other);
            }
            b.a.bind(number);
            b.float(F0, x, slow);
            b.float_right(F1, y, slow);
            b.a.fbr(if not { FCond::NEq } else { FCond::Eq }, F0, F1, yes);
            b.a.jmp(on);
        });
    }
    /// Does a register count as true? Jumps to `yes` if so, or with `not` if it does not.
    fn truthy(&mut self, x: R, not: bool, yes: Label, slow: Label) {
        let (other, on) = (self.a.label(), self.a.label());
        let (good, bad) = if not { (on, yes) } else { (yes, on) };
        self.a.cmp32mi(hi(x), MISC_HI);
        self.a.jcc(Cond::Ne, other);
        // Undefined, null and false are 0, 1 and 2.
        self.a.cmp32mi(r(x), TRUE.0 as u32 as i32);
        self.a.jcc(if not { Cond::Ne } else { Cond::Eq }, yes);
        self.a.bind(on);
        self.later(move |b| {
            b.a.bind(other);
            let whole = b.a.label();
            b.object(T0, x, whole);
            b.a.ld16(T0, Mem::at(T0, OBJ_FLAGS));
            b.a.test32i(T0, MASQUERADES as i32);
            b.a.jcc(Cond::Eq, good);
            b.a.jmp(bad);
            b.a.bind(whole);
            let (float, text) = (b.a.label(), b.a.label());
            b.is_int(x, float);
            b.a.cmp32mi(r(x), 0);
            b.a.jcc(Cond::Ne, good);
            b.a.jmp(bad);
            // 0, -0 and what is not a number are false.
            b.a.bind(float);
            b.a.ld(T0, r(x));
            b.a.cmp(T0, TINT);
            b.a.jcc(Cond::AboveEq, text);
            b.a.fbits(F0, T0);
            b.a.movi(T0, 0);
            b.a.fbits(F1, T0);
            b.a.fbr(FCond::Gt, F0, F1, good);
            b.a.fbr(FCond::Lt, F0, F1, good);
            b.a.jmp(bad);
            b.a.bind(text);
            b.a.mov(T1, T0);
            b.a.shri(T1, 48);
            b.a.cmp32i(T1, STR);
            b.a.jcc(Cond::Ne, slow);
            b.a.pointer(T0);
            b.a.cmp32mi(Mem::at(T0, STR_LEN), 0);
            b.a.jcc(Cond::Ne, good);
            b.a.jmp(bad);
        });
    }
    /// `== null`, which objects that say they are undefined pass as well.
    fn null(&mut self, x: R, not: bool, yes: Label) {
        let (other, on) = (self.a.label(), self.a.label());
        let (good, bad) = if not { (on, yes) } else { (yes, on) };
        self.a.cmp32mi(hi(x), MISC_HI);
        self.a.jcc(Cond::Ne, other);
        self.a.cmp32mi(r(x), 1);
        self.a.jcc(if not { Cond::Above } else { Cond::BelowEq }, yes);
        self.a.bind(on);
        self.later(move |b| {
            b.a.bind(other);
            b.object(T0, x, bad);
            b.a.ld16(T0, Mem::at(T0, OBJ_FLAGS));
            b.a.test32i(T0, MASQUERADES as i32);
            b.a.jcc(Cond::Ne, good);
            b.a.jmp(bad);
        });
    }
    /// Is it undefined, or with `null` that or null, and nothing else?
    fn nullish(&mut self, x: R, null: bool, not: bool, yes: Label) {
        let on = self.a.label();
        self.a.cmp32mi(hi(x), MISC_HI);
        self.a.jcc(Cond::Ne, if not { yes } else { on });
        self.a.cmp32mi(r(x), null as i32);
        self.a.jcc(if not { Cond::Above } else { Cond::BelowEq }, yes);
        self.a.bind(on);
    }
    /// The outcome of a condition as a value.
    fn outcome(&mut self, d: R, test: impl FnOnce(&mut Self, Label, Label)) {
        let slow = self.slow(self.asks());
        let yes = self.a.label();
        test(self, yes, slow);
        self.set(d, FALSE);
        let next = self.next();
        self.a.jmp(next);
        self.a.bind(yes);
        self.set(d, TRUE);
    }
    fn branch(&mut self, by: i32, test: impl FnOnce(&mut Self, Label, Label)) {
        let target = self.target(by);
        let slow = self.slow_jump(target);
        test(self, target, slow);
    }
    /// Round a loop again if a condition holds.
    fn turn(&mut self, by: i32, test: impl FnOnce(&mut Self, Label, Label)) {
        let target = self.target(by);
        let slow = self.slow_jump(target);
        let again = self.a.label();
        test(self, again, slow);
        let next = self.next();
        self.a.jmp(next);
        self.a.bind(again);
        self.back(by);
    }
    /// Jump back in a loop, looking on the way at whether there is something to see to.
    fn back(&mut self, by: i32) {
        let target = self.target(by);
        let at = (self.i as i32 + 1 + by) as usize;
        let tick = self.a.label();
        self.a.count_down(Mem::at(VM, VM_FUEL), tick);
        let due = self.a.label();
        self.a.ld(T4, Mem::at(VM, VM_SINCE));
        self.a.cmpm(T4, Mem::at(VM, VM_MOST));
        self.a.jcc(Cond::Above, due);
        self.a.jmp(target);
        self.later(move |b| {
            b.a.bind(tick);
            b.a.bind(due);
            // As if the jump was made: that is where the interpreter would be.
            b.i = at;
            b.rust(b.stubs.turn);
            b.a.jmp(target);
        });
    }

    // Variables and properties.

    fn epoch(&mut self, site: Reg, not: Label) {
        self.a.ld32(T4, Mem::at(site, SITE_EPOCH));
        self.a.cmp32m(T4, Mem::at(VM, VM_EPOCH));
        self.a.jcc(Cond::Ne, not);
    }
    fn is_empty(&mut self, t: Reg, yes: Label) {
        self.a.movi(T5, EMPTY.0);
        self.a.cmp(t, T5);
        self.a.jcc(Cond::Eq, yes);
    }
    /// The variable of a site, T2, as a place in memory: of the kind that the site is now.
    fn global(&mut self, kind: u8, slow: Label) -> Mem {
        self.a.cmp8mi(Mem::at(T2, SITE_KIND), kind);
        self.a.jcc(Cond::Ne, slow);
        self.epoch(T2, slow);
        self.a.ld(T0, Mem::at(VM, VM_REALM));
        self.a.ld32(T3, Mem::at(T2, SITE_SLOT));
        if kind == 4 {
            // The slot is one of this realm as long as only its own functions use a site. Should that
            // ever change, this keeps it within the list, as the interpreter does.
            self.a.cmpm(T3, Mem::at(T0, REALM_LEX + self.inside.values.1));
            self.a.jcc(Cond::AboveEq, slow);
            let lex = Mem::at(T0, REALM_LEX + self.inside.values.0);
            self.a.ld(T0, lex);
        } else {
            self.a.ld(T0, Mem::at(T0, REALM_GLOBAL));
            self.a.ld(T1, Mem::at(T0, OBJ_SHAPE));
            self.a.cmpm(T1, Mem::at(T2, SITE_SHAPE));
            self.a.jcc(Cond::Ne, slow);
            self.a.ld(T0, Mem::at(T0, OBJ_SLOTS));
        }
        Mem::ix(T0, T3, 3, 0)
    }
    /// A property that is found by a site into T0. `also`: the register after `d` gets the object.
    fn get_prop(&mut self, d: R, o: R, s: u16, also: bool) {
        let slow = self.slow(self.stubs.get_prop);
        let (at, site) = self.site(s);
        let other = self.a.label();
        self.object(T0, o, slow);
        self.a.movi(T2, at as u64);
        self.a.ld(T1, Mem::at(T0, OBJ_SHAPE));
        self.a.cmpm(T1, Mem::at(T2, SITE_SHAPE));
        self.a.jcc(Cond::Ne, slow);
        self.a.ld8(T4, Mem::at(T2, SITE_KIND));
        // Of the object itself or of one it inherits from: what it was last comes first.
        let done = self.a.label();
        self.found(site.kind == 2, site.key, other, slow);
        self.a.bind(done);
        if also {
            self.a.ld(T1, r(o));
            self.a.st(T1, r(d + 1));
        }
        self.a.st(T0, r(d));
        self.later(move |b| {
            b.a.bind(other);
            b.found(site.kind != 2, site.key, slow, slow);
            b.a.jmp(done);
        });
    }
    /// The value for a site of a kind, T4, that fits the shape of the object T0: from the object
    /// itself, or from the holder. Into T0.
    fn found(&mut self, held: bool, key: Key, not: Label, slow: Label) {
        self.a.cmp32i(T4, if held { 2 } else { 1 });
        self.a.jcc(Cond::Ne, not);
        if held {
            self.epoch(T2, slow);
            self.a.ld(T0, Mem::at(T2, SITE_HOLDER));
        }
        self.a.ld32(T4, Mem::at(T2, SITE_SLOT));
        self.a.ld(T0, Mem::at(T0, OBJ_SLOTS));
        self.a.ld(T0, Mem::ix(T0, T4, 3, 0));
        // Of a function, it may not have been made yet.
        if !held && key == a::PROTOTYPE {
            self.is_empty(T0, slow);
        }
    }
    fn set_prop(&mut self, o: R, x: R, s: u16) {
        let slow = self.slow(self.stubs.set_prop);
        let (at, _) = self.site(s);
        let add = self.a.label();
        let next = self.next();
        self.object(T0, o, slow);
        self.a.movi(T2, at as u64);
        self.a.ld(T1, Mem::at(T0, OBJ_SHAPE));
        self.a.cmpm(T1, Mem::at(T2, SITE_SHAPE));
        self.a.jcc(Cond::Ne, slow);
        self.a.ld32(T3, Mem::at(T2, SITE_SLOT));
        self.a.ld(T1, r(x));
        self.a.cmp8mi(Mem::at(T2, SITE_KIND), 1);
        self.a.jcc(Cond::Ne, add);
        self.a.ld(T0, Mem::at(T0, OBJ_SLOTS));
        self.a.st(T1, Mem::ix(T0, T3, 3, 0));
        self.later(move |b| {
            // A new property, as this place added one to an object of this shape before.
            b.a.bind(add);
            b.a.cmp8mi(Mem::at(T2, SITE_KIND), 3);
            b.a.jcc(Cond::Ne, slow);
            b.epoch(T2, slow);
            b.a.ld16(T4, Mem::at(T0, OBJ_FLAGS));
            b.a.and32i(T4, (EXTENSIBLE | IS_PROTO) as i32);
            b.a.cmp32i(T4, EXTENSIBLE as i32);
            b.a.jcc(Cond::Ne, slow);
            b.a.cmp32m(T3, Mem::at(T0, OBJ_CAP));
            b.a.jcc(Cond::AboveEq, slow);
            b.a.ld(T4, Mem::at(T2, SITE_NEXT));
            b.a.st(T4, Mem::at(T0, OBJ_SHAPE));
            b.a.ld(T0, Mem::at(T0, OBJ_SLOTS));
            b.a.st(T1, Mem::ix(T0, T3, 3, 0));
            b.a.jmp(next);
        });
    }
    fn get_len(&mut self, d: R, o: R) {
        let slow = self.slow(self.stubs.one);
        let other = self.a.label();
        let next = self.next();
        self.object(T0, o, other);
        self.a.cmp8mi(Mem::at(T0, OBJ_CLASS), Class::Array as u8);
        self.a.jcc(Cond::Ne, slow);
        self.a.ld32(T0, Mem::at(T0, OBJ_LEN));
        self.a.cmp32i(T0, 0);
        self.a.jcc(Cond::Lt, slow);
        self.set_int(d, T0);
        self.later(move |b| {
            b.a.bind(other);
            b.a.ld(T0, r(o));
            b.a.mov(T1, T0);
            b.a.shri(T1, 48);
            b.a.cmp32i(T1, STR);
            b.a.jcc(Cond::Ne, slow);
            b.a.pointer(T0);
            b.a.ld32(T0, Mem::at(T0, STR_LEN));
            b.set_int(d, T0);
            b.a.jmp(next);
        });
    }
    /// The object and the index of an element into T0 and T1. Then T2 points to the elements, and the
    /// index is less than their number, or it goes on at `past`.
    fn element(&mut self, o: R, i: R, past: Label, slow: Label) {
        self.object(T0, o, slow);
        self.is_int(i, slow);
        self.a.ld32(T1, r(i));
        self.a.cmpm(T1, Mem::at(T0, OBJ_ELEMS + self.inside.values.1));
        self.a.jcc(Cond::AboveEq, past);
        self.a.ld(T2, Mem::at(T0, OBJ_ELEMS + self.inside.values.0));
    }
    fn get_elem(&mut self, d: R, o: R, i: R, also: bool) {
        let slow = self.slow(self.stubs.get_elem);
        let (past, done) = (self.a.label(), self.a.label());
        self.element(o, i, past, slow);
        self.a.ld16(T3, Mem::at(T0, OBJ_FLAGS));
        self.a.test32i(T3, EXOTIC as i32);
        self.a.jcc(Cond::Ne, slow);
        self.a.ld(T0, Mem::ix(T2, T1, 3, 0));
        self.is_empty(T0, slow);
        self.a.bind(done);
        if also {
            self.a.ld(T1, r(o));
            self.a.st(T1, r(d + 1));
        }
        self.a.st(T0, r(d));
        self.later(move |b| {
            b.a.bind(past);
            b.a.call_far(b.stubs.typed_get);
            b.a.cmp32i(T1, 0);
            b.a.jcc(Cond::Eq, done);
            b.a.jmp(slow);
        });
    }
    fn set_elem(&mut self, o: R, i: R, x: R) {
        let slow = self.slow(self.stubs.set_elem);
        let past = self.a.label();
        let next = self.next();
        self.element(o, i, past, slow);
        self.a.ld16(T3, Mem::at(T0, OBJ_FLAGS));
        self.a.test32i(T3, (EXOTIC | FROZEN) as i32);
        self.a.jcc(Cond::Ne, slow);
        self.a.lea(T2, Mem::ix(T2, T1, 3, 0));
        self.a.ld(T0, Mem::at(T2, 0));
        self.is_empty(T0, slow);
        self.a.ld(T0, r(x));
        self.a.st(T0, Mem::at(T2, 0));
        self.later(move |b| {
            b.a.bind(past);
            b.a.ld(T2, r(x));
            b.a.call_far(b.stubs.typed_set);
            b.a.cmp32i(T1, 0);
            b.a.jcc(Cond::Eq, next);
            b.a.jmp(slow);
        });
    }

    // Calls.

    /// Note in the frame where the interpreter would go on, and where this code does.
    fn wait(&mut self, on: Label) {
        let ip = self.ip() + size_of::<Op>() as u64;
        self.a.sti(ip, Mem::at(FP, FRAME_IP));
        self.a.adr(T5, on);
        self.a.st(T5, Mem::at(FP, FRAME_NATIVE));
    }
    /// What was called has returned, with T0; the frame is this one again.
    fn resume(&mut self, d: R, on: Label) {
        self.a.bind(on);
        self.a.st(T0, r(d));
        self.a.ld(T4, Mem::at(FP, FRAME_REALM));
        self.a.st(T4, Mem::at(VM, VM_REALM));
        self.top();
    }
    fn call(&mut self, d: R, b: R, n: u16) {
        let (on, slow) = (self.a.label(), self.a.label());
        self.wait(on);
        self.object(T0, b, slow);
        self.a.cmp8mi(Mem::at(T0, OBJ_DATA), Data::FUNC);
        self.a.jcc(Cond::Ne, slow);
        self.a.ld(T1, Mem::at(T0, DATA_BOX));
        self.a.ld(T4, Mem::at(T1, offset_of!(Closure, code) as i32));
        self.a.ld(T4, Mem::at(T4, self.inside.rc + offset_of!(Code, entry) as i32));
        self.a.cmpi(T4, 0);
        self.a.jcc(Cond::Eq, slow);
        self.a.movi(T2, n as u64);
        self.a.lea(T3, Mem::at(REGS, (b as i32 + 1) * 8));
        self.a.jmpr(T4);
        self.resume(d, on);
        self.later(move |b| {
            b.a.bind(slow);
            let ip = b.ip();
            b.a.movi(ARG, ip);
            b.a.jmp_far(b.stubs.call);
        });
    }
    fn new(&mut self, d: R) {
        let on = self.a.label();
        self.wait(on);
        let ip = self.ip();
        self.a.movi(ARG, ip);
        self.a.jmp_far(self.stubs.new);
        self.resume(d, on);
    }
    /// Return T0.
    fn ret(&mut self) {
        let (flags, go) = (self.a.label(), self.a.label());
        self.a.cmp8mi(Mem::at(FP, FRAME_FLAGS), 0);
        self.a.jcc(Cond::Ne, flags);
        self.a.bind(go);
        if self.body.keeps_args {
            // They are Rust's to free.
            self.a.jmp_far(self.stubs.ret);
        } else {
            self.a.addm(-1, Mem::at(VM, self.inside.frames));
            self.a.addi(FP, -FRAME);
            self.a.ld(REGS, Mem::at(FP, FRAME_REGS));
            self.a.jmpm(Mem::at(FP, FRAME_NATIVE));
        }
        self.later(move |b| {
            b.a.bind(flags);
            // `new` gives the object it made unless the function returns another. The frames that
            // Rust made are its own to leave.
            let rust = b.a.label();
            b.a.cmp8mi(Mem::at(FP, FRAME_FLAGS), NEW);
            b.a.jcc(Cond::Ne, rust);
            b.a.mov(T1, T0);
            b.a.shri(T1, 48);
            b.a.cmp32i(T1, KIND_OBJ as i32);
            b.a.jcc(Cond::Eq, go);
            b.a.ld(T0, r(0));
            b.a.jmp(go);
            b.a.bind(rust);
            b.a.jmp_far(b.stubs.ret);
        });
    }

    fn op(&mut self, op: Op) {
        match op {
            Op::Nop => {}
            Op::Const(d, c) => {
                // Read, not written into the code: scripts choose these bits.
                let at = &self.body.consts[c as usize] as *const Value as u64;
                self.a.movi(T0, at);
                self.a.ld(T0, Mem::at(T0, 0));
                self.a.st(T0, r(d));
            }
            Op::Int(d, n) if n as i16 as i32 == n => self.set(d, Value::int(n)),
            Op::Int(d, _) => {
                // The same goes for larger numbers: they are read from the bytecode.
                let at = match &self.body.ops[self.i] {
                    Op::Int(_, n) => n as *const i32 as u64,
                    _ => unreachable!(),
                };
                self.a.movi(T0, at);
                self.a.ld32(T0, Mem::at(T0, 0));
                self.set_int(d, T0);
            }
            Op::Undef(d) => self.set(d, UNDEFINED),
            Op::UndefN(d, n) => {
                self.a.movi(T0, UNDEFINED.0);
                for i in d..d + n {
                    self.a.st(T0, r(i));
                }
            }
            Op::Null(d) => self.set(d, NULL),
            Op::True(d) => self.set(d, TRUE),
            Op::False(d) => self.set(d, FALSE),
            Op::Empty(d) => self.set(d, EMPTY),
            Op::Move(d, s) => {
                self.a.ld(T0, r(s));
                self.a.st(T0, r(d));
            }

            Op::Add(d, x, y) => self.math(d, x, In(y), '+'),
            Op::AddI(d, x, n) => self.math(d, x, Int(n as i32), '+'),
            Op::Sub(d, x, y) => self.math(d, x, In(y), '-'),
            Op::SubI(d, x, n) => self.math(d, x, Int(n as i32), '-'),
            Op::Mul(d, x, y) => self.math(d, x, In(y), '*'),
            Op::MulI(d, x, n) => self.math(d, x, Int(n as i32), '*'),
            Op::Div(d, x, y) => self.div(d, x, y),
            Op::Mod(d, x, y) => self.rem(d, x, y),
            Op::BitAnd(d, x, y) => self.bit(d, x, In(y), |a, _| a.and32(T0, T1)),
            Op::BitOr(d, x, y) => self.bit(d, x, In(y), |a, _| a.or32(T0, T1)),
            Op::BitXor(d, x, y) => self.bit(d, x, In(y), |a, _| a.xor32(T0, T1)),
            Op::Shl(d, x, y) => self.bit(d, x, In(y), |a, _| a.shl32(T0, T1)),
            Op::Shr(d, x, y) => self.bit(d, x, In(y), |a, _| a.sar32(T0, T1)),
            Op::AndI(d, x, n) => self.bit(d, x, Int(n as i32), |a, y| if let Int(n) = y { a.and32i(T0, n) }),
            Op::OrI(d, x, n) => self.bit(d, x, Int(n as i32), |a, y| match y {
                // `x | 0`: it has been made a whole number already.
                Int(0) => {}
                Int(n) => a.or32i(T0, n),
                In(_) => {}
            }),
            Op::ShlI(d, x, n) => self.bit(d, x, Int(n as i32 & 31), |a, y| if let Int(n) = y { a.shl32i(T0, n as u8) }),
            Op::ShrI(d, x, n) => self.bit(d, x, Int(n as i32 & 31), |a, y| if let Int(n) = y { a.sar32i(T0, n as u8) }),
            Op::BitNot(d, x) => self.bit(d, x, Int(0), |a, _| a.not32(T0)),
            Op::UShr(d, x, y) => self.ushr(d, x, In(y)),
            Op::UShrI(d, x, n) => self.ushr(d, x, Int(n as i32)),
            Op::Neg(d, x) => self.neg(d, x),
            Op::Plus(d, x) | Op::ToNumeric(d, x) => {
                let slow = self.slow(self.stubs.one);
                self.a.ld(T0, r(x));
                self.a.mov(T1, T0);
                self.a.shri(T1, 48);
                self.a.cmp32i(T1, KIND_INT as i32);
                self.a.jcc(Cond::Above, slow);
                self.a.st(T0, r(d));
            }
            Op::Inc(d, x) => self.step(d, x, 1, None),
            Op::Dec(d, x) => self.step(d, x, -1, None),
            Op::PostInc(d, x) => self.step(x, x, 1, Some(d)),
            Op::PostDec(d, x) => self.step(x, x, -1, Some(d)),
            Op::Not(d, x) => self.outcome(d, |b, yes, slow| b.truthy(x, true, yes, slow)),

            Op::Lt(d, x, y) => self.outcome(d, |b, yes, slow| b.less(x, In(y), Cond::Lt, false, yes, slow)),
            Op::Le(d, x, y) => self.outcome(d, |b, yes, slow| b.less(x, In(y), Cond::Le, false, yes, slow)),
            Op::Gt(d, x, y) => self.outcome(d, |b, yes, slow| b.less(x, In(y), Cond::Gt, false, yes, slow)),
            Op::Ge(d, x, y) => self.outcome(d, |b, yes, slow| b.less(x, In(y), Cond::Ge, false, yes, slow)),
            Op::SEq(d, x, y) => self.outcome(d, |b, yes, slow| b.same(x, In(y), false, false, yes, slow)),
            Op::SNe(d, x, y) => self.outcome(d, |b, yes, slow| b.same(x, In(y), false, true, yes, slow)),
            Op::Eq(d, x, y) => self.outcome(d, |b, yes, slow| b.same(x, In(y), true, false, yes, slow)),
            Op::Ne(d, x, y) => self.outcome(d, |b, yes, slow| b.same(x, In(y), true, true, yes, slow)),

            Op::Jmp(o) => {
                let to = self.target(o);
                self.a.jmp(to);
            }
            Op::JT(x, o) => self.branch(o, |b, yes, slow| b.truthy(x, false, yes, slow)),
            Op::JF(x, o) => self.branch(o, |b, yes, slow| b.truthy(x, true, yes, slow)),
            Op::JNullish(x, o) => self.branch(o, |b, yes, _| b.nullish(x, true, false, yes)),
            Op::JNotNullish(x, o) => self.branch(o, |b, yes, _| b.nullish(x, true, true, yes)),
            Op::JUndef(x, o) => self.branch(o, |b, yes, _| b.nullish(x, false, false, yes)),
            Op::JNotUndef(x, o) => self.branch(o, |b, yes, _| b.nullish(x, false, true, yes)),
            Op::JEqNull(x, o) => self.branch(o, |b, yes, _| b.null(x, false, yes)),
            Op::JNeNull(x, o) => self.branch(o, |b, yes, _| b.null(x, true, yes)),
            Op::JLt(x, y, o) => self.branch(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Lt, false, yes, slow)),
            Op::JLe(x, y, o) => self.branch(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Le, false, yes, slow)),
            Op::JGt(x, y, o) => self.branch(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Gt, false, yes, slow)),
            Op::JGe(x, y, o) => self.branch(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Ge, false, yes, slow)),
            Op::JNLt(x, y, o) => self.branch(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Lt, true, yes, slow)),
            Op::JNLe(x, y, o) => self.branch(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Le, true, yes, slow)),
            Op::JNGt(x, y, o) => self.branch(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Gt, true, yes, slow)),
            Op::JNGe(x, y, o) => self.branch(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Ge, true, yes, slow)),
            Op::JLtI(x, n, o) => self.branch(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Lt, false, yes, slow)),
            Op::JLeI(x, n, o) => self.branch(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Le, false, yes, slow)),
            Op::JGtI(x, n, o) => self.branch(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Gt, false, yes, slow)),
            Op::JGeI(x, n, o) => self.branch(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Ge, false, yes, slow)),
            Op::JNLtI(x, n, o) => self.branch(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Lt, true, yes, slow)),
            Op::JNLeI(x, n, o) => self.branch(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Le, true, yes, slow)),
            Op::JNGtI(x, n, o) => self.branch(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Gt, true, yes, slow)),
            Op::JNGeI(x, n, o) => self.branch(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Ge, true, yes, slow)),
            Op::JSEq(x, y, o) => self.branch(o as i32, |b, yes, slow| b.same(x, In(y), false, false, yes, slow)),
            Op::JSNe(x, y, o) => self.branch(o as i32, |b, yes, slow| b.same(x, In(y), false, true, yes, slow)),
            Op::JSEqI(x, n, o) => self.branch(o as i32, |b, yes, slow| b.same(x, Int(n as i32), false, false, yes, slow)),
            Op::JSNeI(x, n, o) => self.branch(o as i32, |b, yes, slow| b.same(x, Int(n as i32), false, true, yes, slow)),
            Op::JEq(x, y, o) => self.branch(o as i32, |b, yes, slow| b.same(x, In(y), true, false, yes, slow)),
            Op::JNe(x, y, o) => self.branch(o as i32, |b, yes, slow| b.same(x, In(y), true, true, yes, slow)),

            Op::Loop(o) => self.back(o),
            Op::LLt(x, y, o) => self.turn(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Lt, false, yes, slow)),
            Op::LLe(x, y, o) => self.turn(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Le, false, yes, slow)),
            Op::LGt(x, y, o) => self.turn(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Gt, false, yes, slow)),
            Op::LGe(x, y, o) => self.turn(o as i32, |b, yes, slow| b.less(x, In(y), Cond::Ge, false, yes, slow)),
            Op::LNe(x, y, o) => self.turn(o as i32, |b, yes, slow| b.same(x, In(y), true, true, yes, slow)),
            Op::LSNe(x, y, o) => self.turn(o as i32, |b, yes, slow| b.same(x, In(y), false, true, yes, slow)),
            Op::LLtI(x, n, o) => self.turn(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Lt, false, yes, slow)),
            Op::LLeI(x, n, o) => self.turn(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Le, false, yes, slow)),
            Op::LGtI(x, n, o) => self.turn(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Gt, false, yes, slow)),
            Op::LGeI(x, n, o) => self.turn(o as i32, |b, yes, slow| b.less(x, Int(n as i32), Cond::Ge, false, yes, slow)),
            Op::LT(x, o) => self.turn(o, |b, yes, slow| b.truthy(x, false, yes, slow)),
            Op::LNeNull(x, o) => self.turn(o, |b, yes, _| b.null(x, true, yes)),

            Op::ClosureEnv(d) => {
                self.a.ld(T0, Mem::at(FP, FRAME_ENV));
                self.a.st(T0, r(d));
            }
            Op::GetEnv(d, e, i) | Op::GetEnvC(d, e, i) => {
                self.a.ld(T0, r(e));
                self.scope(T0);
                self.a.ld(T0, Mem::at(T0, ENV_SLOTS));
                self.a.ld(T0, Mem::at(T0, i as i32 * 8));
                self.a.st(T0, r(d));
            }
            Op::SetEnv(e, i, s) => {
                self.a.ld(T0, r(e));
                self.scope(T0);
                self.a.ld(T0, Mem::at(T0, ENV_SLOTS));
                self.a.ld(T1, r(s));
                self.a.st(T1, Mem::at(T0, i as i32 * 8));
            }
            Op::GetUp(d, h, i) | Op::GetUpC(d, h, i) => {
                self.up(h);
                self.a.ld(T0, Mem::at(T0, i as i32 * 8));
                self.a.st(T0, r(d));
            }
            Op::SetUp(h, i, s) => {
                self.up(h);
                self.a.ld(T1, r(s));
                self.a.st(T1, Mem::at(T0, i as i32 * 8));
            }
            Op::Check(x, _) | Op::CheckThis(x) => {
                let slow = self.slow(self.stubs.one);
                self.a.ld(T0, r(x));
                self.is_empty(T0, slow);
            }
            Op::GetGlobal(d, s) | Op::GetGlobalSoft(d, s) => {
                let slow = self.slow(self.stubs.one);
                let (at, site) = self.site(s);
                self.a.movi(T2, at as u64);
                let m = self.global(if site.kind == 1 { 1 } else { 4 }, slow);
                self.a.ld(T0, m);
                self.is_empty(T0, slow);
                self.a.st(T0, r(d));
            }
            Op::SetGlobal(x, s) => {
                let slow = self.slow(self.stubs.one);
                let (at, site) = self.site(s);
                self.a.movi(T2, at as u64);
                let m = self.global(if site.kind == 1 { 1 } else { 4 }, slow);
                self.a.ld(T1, r(x));
                self.a.st(T1, m);
            }
            Op::GlobalThis(d) => {
                self.a.ld(T0, Mem::at(VM, VM_REALM));
                self.a.ld(T0, Mem::at(T0, REALM_THIS));
                self.a.st(T0, r(d));
            }
            Op::Callee(d) => {
                self.a.ld(T0, Mem::at(FP, FRAME_FUNC));
                self.a.or(T0, TOBJ);
                self.a.st(T0, r(d));
            }
            Op::NewTarget(d) => {
                self.a.ld(T0, Mem::at(FP, FRAME_NEW_TARGET));
                self.a.st(T0, r(d));
            }

            Op::GetProp(d, o, s) => self.get_prop(d, o, s, false),
            Op::GetMethod(d, o, s) => self.get_prop(d, o, s, true),
            Op::SetProp(o, x, s) => self.set_prop(o, x, s),
            Op::GetLen(d, o, _) => self.get_len(d, o),
            Op::GetElem(d, o, i) => self.get_elem(d, o, i, false),
            Op::GetElemMethod(d, o, i) => self.get_elem(d, o, i, true),
            Op::SetElem(o, i, x) => self.set_elem(o, i, x),

            Op::Call(d, b, n) => self.call(d, b, n),
            Op::New(d, ..) => self.new(d),
            Op::Ret(x) => {
                self.a.ld(T0, r(x));
                self.ret();
            }
            Op::RetUndef => {
                self.a.movi(T0, UNDEFINED.0);
                self.ret();
            }
            Op::RetDerived(x, this) => {
                let fine = self.a.label();
                self.a.ld(T0, r(x));
                self.a.mov(T1, T0);
                self.a.shri(T1, 48);
                self.a.cmp32i(T1, KIND_OBJ as i32);
                self.a.jcc(Cond::Eq, fine);
                self.rust(self.stubs.derived);
                self.a.ld(T0, r(this));
                self.a.bind(fine);
                self.ret();
            }

            // These jump, or not, as Rust says.
            Op::IterStep(_, _, o) | Op::IterResult(_, _, o) | Op::ForInNext(_, _, o) => {
                self.rust(self.stubs.one);
                self.a.cmp32i(T0, 0);
                let to = self.target(o as i32);
                self.a.jcc(Cond::Ne, to);
            }
            Op::InstanceOf(..) | Op::TypeOf(..) | Op::MakeArgs(..) | Op::NewEnv(..) | Op::Closure(..) | Op::Object(..) | Op::Array(..) | Op::Push(..) | Op::DefProp(..) => self.rust(self.stubs.make),
            // The rest is done by Rust and goes on with the next instruction, or throws.
            _ => self.rust(self.stubs.one),
        }
    }

    /// The variables of the scope `h` out from that of the function, into T0.
    fn up(&mut self, h: u16) {
        self.a.ld(T0, Mem::at(FP, FRAME_ENV));
        self.scope(T0);
        for _ in 0..h {
            self.a.ld(T0, Mem::at(T0, ENV_PARENT));
            self.scope(T0);
        }
        self.a.ld(T0, Mem::at(T0, ENV_SLOTS));
    }
}
