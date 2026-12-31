//! Bytecode: instructions for a machine with registers. Register 0 is `this`, then come the
//! parameters, the variables and what expressions need in between.

use crate::ast::*;
use crate::heap::Heap;
use crate::value::*;
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

pub type R = u16;

#[derive(Clone, Copy, Debug)]
#[rustfmt::skip]
pub enum Op {
    // Values.
    Const(R, u32), Int(R, i32), Undef(R), Null(R), True(R), False(R), Empty(R), Move(R, R),
    /// Undefined into as many registers as the second says, from the first on.
    UndefN(R, u16),
    // Operators: result, left, right.
    Add(R, R, R), Sub(R, R, R), Mul(R, R, R), Div(R, R, R), Mod(R, R, R), Exp(R, R, R),
    BitAnd(R, R, R), BitOr(R, R, R), BitXor(R, R, R), Shl(R, R, R), Shr(R, R, R), UShr(R, R, R),
    Eq(R, R, R), Ne(R, R, R), SEq(R, R, R), SNe(R, R, R), Lt(R, R, R), Le(R, R, R), Gt(R, R, R), Ge(R, R, R),
    In(R, R, R), InstanceOf(R, R, R),
    // With a small integer on the right.
    AddI(R, R, i16), SubI(R, R, i16), MulI(R, R, i16), AndI(R, R, i16), OrI(R, R, i16), ShlI(R, R, i16), ShrI(R, R, i16), UShrI(R, R, i16),
    Neg(R, R), Plus(R, R), Not(R, R), BitNot(R, R), TypeOf(R, R), Inc(R, R), Dec(R, R),
    /// `x++` and `x--` of a variable in a register: the old value as a number, and the variable.
    PostInc(R, R), PostDec(R, R), ToNumeric(R, R), ToStr(R, R), ToKey(R, R),
    /// Join registers from the second on, as many as the third says, to a string.
    Concat(R, R, u16),
    // Jumps, counted from the next instruction.
    Jmp(i32), JT(R, i32), JF(R, i32), JNullish(R, i32), JNotNullish(R, i32), JUndef(R, i32), JNotUndef(R, i32),
    /// `== null` and `!= null`, which objects that say they are undefined pass as well.
    JEqNull(R, i32), JNeNull(R, i32),
    JLt(R, R, i16), JLe(R, R, i16), JGt(R, R, i16), JGe(R, R, i16), JNLt(R, R, i16), JNLe(R, R, i16), JNGt(R, R, i16), JNGe(R, R, i16),
    JSEq(R, R, i16), JSNe(R, R, i16), JEq(R, R, i16), JNe(R, R, i16),
    JLtI(R, i16, i16), JLeI(R, i16, i16), JGtI(R, i16, i16), JGeI(R, i16, i16), JNLtI(R, i16, i16), JNLeI(R, i16, i16), JNGtI(R, i16, i16), JNGeI(R, i16, i16),
    JSEqI(R, i16, i16), JSNeI(R, i16, i16),
    Loop(i32),
    /// The test at the end of a loop and the jump back to its start in one: `Loop` if it holds.
    LLt(R, R, i16), LLe(R, R, i16), LGt(R, R, i16), LGe(R, R, i16), LNe(R, R, i16), LSNe(R, R, i16),
    LLtI(R, i16, i16), LLeI(R, i16, i16), LGtI(R, i16, i16), LGeI(R, i16, i16),
    LT(R, i32), LNeNull(R, i32),
    // Scopes: result, the scope around it, how many variables.
    NewEnv(R, R, u16), CopyEnv(R, R), ClosureEnv(R),
    GetEnv(R, R, u16), GetEnvC(R, R, u16), SetEnv(R, u16, R),
    GetUp(R, u16, u16), GetUpC(R, u16, u16), SetUp(u16, u16, R),
    /// Throw if a variable has no value yet; its name.
    Check(R, u32), CheckThis(R),
    GetGlobal(R, u16), GetGlobalSoft(R, u16), SetGlobal(R, u16), InitLex(R, u32), GlobalThis(R),
    // Properties: result, object, site. Sites remember where they found the property last time.
    GetProp(R, R, u16), SetProp(R, R, u16), GetElem(R, R, R), SetElem(R, R, R), GetLen(R, R, u16),
    /// For a call of a method: also puts the object in the register after the result.
    GetMethod(R, R, u16), GetElemMethod(R, R, R),
    DelElem(R, R, R), HasName(R, R, u16), DelName(R, u32),
    GetPrivate(R, R, R), SetPrivate(R, R, R), HasPrivate(R, R, R), DefPrivate(R, R, R),
    /// A private method: object, name, function.
    DefPrivateMethod(R, R, R), DefPrivateGet(R, R, R), DefPrivateSet(R, R, R),
    // `super`: from the register on: home object, key, `this`, and the value to set.
    GetSuper(R, R), SetSuper(R),
    // Calls: result, base, number of arguments. At base are the function, `this`, the arguments.
    Call(R, R, u16), New(R, R, u16), CallSpread(R, R), NewSpread(R, R), Eval(R, R, u16),
    /// Base: the function being run, `new.target`, the arguments or an array of them.
    SuperCall(R, R, u16), SuperSpread(R, R), RunFields(R, R),
    Ret(R), RetUndef, RetDerived(R, R),
    // Objects.
    Closure(R, u16, R), Object(R), Array(R, u32), Push(R, R), PushHole(R), Spread(R, R),
    DefProp(R, R, u16), DefElem(R, R, R), DefMethod(R, R, R), DefGet(R, R, R), DefSet(R, R, R), DefGetH(R, R, R), DefSetH(R, R, R),
    SetProto(R, R), CopyProps(R, R), CopyRest(R, R, R), SetHome(R, R), SetName(R, R, u16), Regex(R, u32), Template(R, u32),
    /// Result (and the prototype after it), parent or empty, constructor.
    Class(R, R, R), SetFields(R, R), PrivateName(R, R),
    MakeArgs(R, R), MakeRest(R, u16), Callee(R), NewTarget(R), ToObj(R, R), NullProto(R),
    // Iteration: three registers hold the iterator, its `next` and whether it is done.
    Iter(R, R), AsyncIter(R, R), IterNext(R, R), IterStep(R, R, i16), IterClose(R), IterCloseQuiet(R, R), IterRest(R, R),
    /// Call `next` and keep the raw result, for loops that await it.
    IterCall(R, R), IterResult(R, R, i16), AsyncClose(R, R), CheckObj(R),
    ForIn(R, R), ForInNext(R, R, i16),
    Throw(R), ThrowConst(u32), ThrowNullish(R),
    // Generators.
    GenStart, Yield(R, R), Await(R, R), StarCall(R, i32), StarYield(R), StarResult(R, i32),
    Import(R, R, R), ImportMeta(R), GetImport(R, u32),
    Nop,
}

/// What a place in the code remembers about the property it asks for.
#[derive(Clone, Copy)]
pub struct Site {
    pub key: Key,
    /// 0: nothing yet. 1: in the object. 2: in `holder`. 3: a new property, which leads to `next`.
    /// 4: a variable declared by a script. 5: not there at all. 6: a getter in the holder. 7: in the prototype of a primitive value.
    pub kind: u8,
    /// For 7, the tag of the primitive values it is about.
    pub prim: u16,
    pub slot: u32,
    pub epoch: u32,
    pub shape: *mut Shape,
    pub holder: *mut Obj,
    pub next: *mut Shape,
}

impl Site {
    pub fn new(key: Key) -> Site {
        Site { key, kind: 0, prim: 0, slot: 0, epoch: 0, shape: std::ptr::null_mut(), holder: std::ptr::null_mut(), next: std::ptr::null_mut() }
    }
}

pub struct Handler {
    pub from: u32,
    pub to: u32,
    pub target: u32,
    /// Where the exception goes.
    pub reg: R,
    /// Written as `catch`, which does not see a generator being told to return.
    pub user: bool,
}

/// A function as code. What it needs to be called is known at once; the rest is compiled when it
/// is first called.
pub struct Code {
    pub func: Rc<Func>,
    pub program: Rc<Program>,
    /// The scope it is in, or that its variables are looked up from.
    pub nparams: u16,
    pub strict: bool,
    pub is_async: bool,
    pub is_gen: bool,
    /// Can `new` be used on it?
    pub ctor: bool,
    pub body: OnceCell<Body>,
    pub name: Cell<Key>,
    /// Where machine code that calls it enters its machine code; null if it cannot.
    pub entry: Cell<*const u8>,
}

pub struct Body {
    pub ops: Vec<Op>,
    pub consts: Vec<Value>,
    pub sites: std::cell::UnsafeCell<Vec<Site>>,
    pub funcs: Vec<Rc<Code>>,
    pub handlers: Vec<Handler>,
    /// Where instructions come from: number and offset in the source.
    pub places: Vec<(u32, Pos)>,
    pub nregs: u32,
    /// All arguments are kept, for `arguments` or a rest parameter.
    pub keeps_args: bool,
    /// Calls of it can start the quick way: no `arguments` to keep, and not an async function.
    pub quick: bool,
    /// Sloppy code that uses `this`: whatever it is called with is made an object first.
    pub coerce_this: bool,
    /// The slots of parameters that `arguments` shares.
    pub mapped: Option<Vec<u32>>,
    pub templates: Vec<(Rc<Vec<Quasi>>, Cell<Value>)>,
    /// How many calls and turns of loops are left before it is worth compiling.
    pub heat: Cell<u32>,
    /// Its machine code, once it was.
    pub native: OnceCell<crate::jit::Native>,
}

impl Code {
    pub fn new(func: Rc<Func>, program: Rc<Program>) -> Code {
        let k = func.kind;
        Code {
            nparams: func.params.len() as u16,
            strict: func.strict,
            is_async: func.is_async,
            is_gen: func.is_gen,
            ctor: (k == FuncKind::Normal && !func.is_async && !func.is_gen) || matches!(k, FuncKind::Ctor | FuncKind::DerivedCtor),
            name: Cell::new(func.name.get().copied().unwrap_or(Key::NONE)),
            func,
            program,
            body: OnceCell::new(),
            entry: Cell::new(std::ptr::null()),
        }
    }
    /// Are the parameters just names? If not, `arguments` does not follow them.
    pub fn simple(&self) -> bool {
        self.func.rest.is_none() && self.func.params.iter().all(|p| p.default.is_none() && matches!(p.pat, Pat::Name(..)))
    }
    pub fn trace(&self, h: &mut Heap) {
        let Some(b) = self.body.get() else { return };
        for &c in &b.consts {
            h.mark(c);
        }
        for t in &b.templates {
            h.mark(t.1.get());
        }
        for s in unsafe { &*b.sites.get() } {
            if !s.shape.is_null() {
                h.mark_shape(Gc(s.shape));
            }
            if !s.next.is_null() {
                h.mark_shape(Gc(s.next));
            }
            if !s.holder.is_null() {
                h.mark_obj(Gc(s.holder));
            }
        }
        for f in &b.funcs {
            f.trace(h);
        }
    }
}
