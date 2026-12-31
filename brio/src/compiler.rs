//! Syntax tree to bytecode, a function at a time.

use crate::ast::*;
use crate::atoms::*;
use crate::code::*;
use crate::value::*;
use std::cell::{Cell, OnceCell};
use crate::atoms::QuickMap;
use std::rc::Rc;

const NO_REG: R = u16::MAX;

/// Where a variable is.
#[derive(Clone, Copy)]
enum Loc {
    Reg(R),
    /// In a scope that a register holds.
    Env(R, u16),
    /// In a scope around the function: how many out, and the slot.
    Up(u16, u16),
    Global,
}

struct Var {
    loc: Loc,
    kind: Kind,
    early: bool,
}

/// What stands between a jump out of a statement and its target.
enum Ctl {
    /// A loop, a `switch` or a labelled statement: its labels, and the jumps to patch.
    Target { labels: Vec<Key>, is_loop: bool, plain: bool, breaks: Vec<usize>, continues: Vec<usize> },
    /// An iterator to close.
    Iter { reg: R, is_async: bool },
    /// A `finally`: the registers for what to do after it and with what value, and the jumps to it.
    Finally { kind: R, value: R, exits: Vec<Exit>, jumps: Vec<usize> },
}

#[derive(Clone, PartialEq)]
enum Exit {
    Break(Option<Key>),
    Continue(Option<Key>),
    Return,
}

/// What a place that remembers about a property or a variable is used for.
#[derive(Clone, Copy)]
enum How {
    Get,
    Set,
    Define,
    Name,
    SetName,
}

pub struct Compiler<'a> {
    core: &'a mut Core,
    program: Rc<Program>,
    func: Rc<Func>,
    scope: ScopeId,
    ops: Vec<Op>,
    consts: Vec<Value>,
    const_map: QuickMap<u64, u32>,
    sites: Vec<Site>,
    /// In a function with very many property accesses, the place the later ones of a name share.
    shared_sites: QuickMap<u64, u16>,
    funcs: Vec<Rc<Code>>,
    handlers: Vec<Handler>,
    places: Vec<(u32, Pos)>,
    templates: Vec<(Rc<Vec<Quasi>>, Cell<Value>)>,
    next: R,
    max: R,
    regs: QuickMap<(ScopeId, u32), R>,
    /// The registers that hold the cells of the scopes that have one.
    envs: QuickMap<ScopeId, R>,
    /// The innermost of them.
    env: R,
    ctl: Vec<Ctl>,
    chains: Vec<Vec<usize>>,
    /// Where a script keeps the value of its last expression.
    result: Option<R>,
    keeps_args: bool,
    coerce_this: bool,
    mapped: Option<Vec<u32>>,
    /// Jumps got too long for the short forms.
    long: bool,
    plain: bool,
    labels: Vec<Key>,
    /// Code that closes iterators on the way out, which their handlers leave out.
    gaps: Vec<(usize, usize)>,
}

/// Compile the body of a function.
pub fn compile(core: &mut Core, code: &Code) -> Body {
    let body = run(core, code, false);
    match body {
        Some(b) => b,
        None => run(core, code, true).expect("long jumps always fit"),
    }
}

fn run(core: &mut Core, code: &Code, plain: bool) -> Option<Body> {
    let func = code.func.clone();
    let mut c = Compiler {
        core,
        program: code.program.clone(),
        scope: func.scope,
        ops: Vec::new(),
        consts: Vec::new(),
        const_map: QuickMap::default(),
        sites: Vec::new(),
        shared_sites: QuickMap::default(),
        funcs: Vec::new(),
        handlers: Vec::new(),
        places: Vec::new(),
        templates: Vec::new(),
        next: 1 + func.params.len() as R,
        max: 1 + func.params.len() as R,
        regs: QuickMap::default(),
        envs: QuickMap::default(),
        env: NO_REG,
        ctl: Vec::new(),
        chains: Vec::new(),
        result: None,
        keeps_args: false,
        coerce_this: false,
        mapped: None,
        long: false,
        plain,
        labels: Vec::new(),
        gaps: Vec::new(),
        func: func.clone(),
    };
    c.function(&func);
    if c.long {
        return None;
    }
    Some(Body {
        ops: c.ops,
        consts: c.consts,
        sites: c.sites.into(),
        funcs: c.funcs,
        handlers: c.handlers,
        places: c.places,
        nregs: c.max as u32 + 2,
        keeps_args: c.keeps_args,
        quick: !c.keeps_args && !code.is_async,
        coerce_this: c.coerce_this,
        mapped: c.mapped,
        templates: c.templates,
        heat: Cell::new(u32::MAX),
        native: OnceCell::new(),
    })
}

/// Whether a scope has a cell. Scripts keep their variables with the global object.
fn has_env(s: &Scope) -> bool {
    s.cells > 0 && s.kind != ScopeKind::Script
}

/// Does evaluating this change variables of the function? Calls cannot: what closures change is
/// in cells.
fn assigns(e: &Expr) -> bool {
    let any = |l: &[Expr]| l.iter().any(assigns);
    match e {
        Expr::Num(_) | Expr::Str(_) | Expr::Big(_) | Expr::Null | Expr::Bool(_) | Expr::Hole | Expr::Regex(..) | Expr::Var(..) | Expr::Func(_) | Expr::SuperMember(..) | Expr::ImportMeta => false,
        Expr::Bin(_, a, b, _) | Expr::Log(_, a, b) | Expr::Index(a, b, _, _) => assigns(a) || assigns(b),
        Expr::Unary(_, a, _) | Expr::Member(a, ..) | Expr::Private(a, ..) | Expr::Chain(a) | Expr::Spread(a) | Expr::SuperIndex(a, _) | Expr::PrivateIn(_, a, _) => assigns(a),
        Expr::Cond(a, b, c) => assigns(a) || assigns(b) || assigns(c),
        Expr::Call(f, l, ..) | Expr::New(f, l, _) => assigns(f) || any(l),
        Expr::Array(l) | Expr::Seq(l) | Expr::Template(_, l) => any(l),
        _ => true,
    }
}

/// Could evaluating this change the variable called `n`? Only by assigning to that name: what
/// closures change is in cells, never in a register.
fn changes(e: &Expr, n: Key) -> bool {
    let any = |l: &[Expr]| l.iter().any(|e| changes(e, n));
    let target = |t: &Expr| match t {
        Expr::Var(m, _) => *m == n,
        t => changes(t, n),
    };
    match e {
        Expr::Bin(_, a, b, _) | Expr::Log(_, a, b) | Expr::Index(a, b, _, _) => changes(a, n) || changes(b, n),
        Expr::Unary(_, a, _) | Expr::Member(a, ..) | Expr::Private(a, ..) | Expr::Chain(a) | Expr::Spread(a) | Expr::SuperIndex(a, _) | Expr::PrivateIn(_, a, _) => changes(a, n),
        Expr::Cond(a, b, c) => changes(a, n) || changes(b, n) || changes(c, n),
        Expr::Call(f, l, ..) | Expr::New(f, l, _) => changes(f, n) || any(l),
        Expr::Array(l) | Expr::Seq(l) | Expr::Template(_, l) => any(l),
        Expr::Update(_, _, t, _) => target(t),
        Expr::Assign(p, v, _) => match &**p {
            Pat::Name(m, _) => *m == n || changes(v, n),
            Pat::Expr(t) => target(t) || changes(v, n),
            _ => true,
        },
        Expr::AssignOp(_, t, v, _) | Expr::AssignLog(_, t, v, _) => target(t) || changes(v, n),
        e => assigns(e),
    }
}

/// The variable whose own register may be what an expression gives as its value.
fn var_of(e: &Expr) -> Option<Key> {
    match e {
        Expr::Var(n, _) => Some(*n),
        Expr::Update(true, _, t, _) => var_of(t),
        Expr::Seq(l) => l.last().and_then(var_of),
        _ => None,
    }
}

/// Is the value of `l` safe in the register it comes in while `later` is evaluated?
fn stays(l: &Expr, later: &Expr) -> bool {
    match var_of(l) {
        Some(n) => !changes(later, n),
        None => true,
    }
}

/// What an assignment evaluates between its target and the store: all the target must outlast.
#[derive(Clone, Copy)]
enum Keep<'a> {
    Always,
    Over(&'a Expr),
    Never,
}

impl Keep<'_> {
    fn temp(self, e: &Expr) -> bool {
        match self {
            Keep::Always => true,
            Keep::Over(later) => !stays(e, later),
            Keep::Never => false,
        }
    }
}

/// A function or class without a name of its own takes that of what it is assigned to.
fn nameless(e: &Expr) -> bool {
    match e {
        Expr::Func(f) => f.name.get().is_none(),
        Expr::Class(c) => c.name.is_none(),
        _ => false,
    }
}

impl<'a> Compiler<'a> {
    // Emitting.

    fn emit(&mut self, op: Op) -> usize {
        self.ops.push(op);
        self.ops.len() - 1
    }
    /// Undefined for a variable at the start of a function, where nothing jumps to: those of
    /// registers in a row are one instruction.
    fn undef(&mut self, r: R) {
        match self.ops.last_mut() {
            Some(Op::Undef(s)) if *s + 1 == r => {
                let s = *s;
                *self.ops.last_mut().unwrap() = Op::UndefN(s, 2);
            }
            Some(Op::UndefN(s, n)) if *s + *n == r => *n += 1,
            _ => {
                self.emit(Op::Undef(r));
            }
        }
    }
    fn place(&mut self, pos: Pos) {
        let n = self.ops.len() as u32;
        if self.places.last().is_some_and(|p| p.0 == n) {
            self.places.pop();
        }
        self.places.push((n, pos));
    }
    fn here(&self) -> usize {
        self.ops.len()
    }
    fn patch(&mut self, at: usize) {
        let to = self.here();
        self.patch_to(at, to);
    }
    fn patch_to(&mut self, at: usize, to: usize) {
        let d = to as i64 - at as i64 - 1;
        let short = d as i16;
        let mut fits = true;
        use Op::*;
        match &mut self.ops[at] {
            Jmp(o) | JT(_, o) | JF(_, o) | JNullish(_, o) | JNotNullish(_, o) | JUndef(_, o) | JNotUndef(_, o) | JEqNull(_, o) | JNeNull(_, o) | Loop(o) | LT(_, o) | LNeNull(_, o) | StarCall(_, o) | StarResult(_, o) => *o = d as i32,
            JLt(_, _, o) | JLe(_, _, o) | JGt(_, _, o) | JGe(_, _, o) | JNLt(_, _, o) | JNLe(_, _, o) | JNGt(_, _, o) | JNGe(_, _, o) | JSEq(_, _, o) | JSNe(_, _, o) | JEq(_, _, o)
            | JNe(_, _, o) | JLtI(_, _, o) | JLeI(_, _, o) | JGtI(_, _, o) | JGeI(_, _, o) | JNLtI(_, _, o) | JNLeI(_, _, o) | JNGtI(_, _, o) | JNGeI(_, _, o) | JSEqI(_, _, o)
            | JSNeI(_, _, o) | LLt(_, _, o) | LLe(_, _, o) | LGt(_, _, o) | LGe(_, _, o) | LNe(_, _, o) | LSNe(_, _, o) | LLtI(_, _, o) | LLeI(_, _, o) | LGtI(_, _, o) | LGeI(_, _, o) | IterStep(_, _, o) | ForInNext(_, _, o) | IterResult(_, _, o) => {
                *o = short;
                fits = short as i64 == d;
            }
            op => unreachable!("no jump: {op:?}"),
        }
        self.long |= !fits;
    }
    fn patch_all(&mut self, list: Vec<usize>) {
        for j in list {
            self.patch(j);
        }
    }
    /// The end of a loop whose test was just compiled: `back` are its jumps for going round
    /// again, `done` those for leaving.
    fn turn(&mut self, top: usize, back: Vec<usize>, done: Vec<usize>) {
        use Op::*;
        // One jump that decides, with nothing after it: it goes back by itself.
        if let [j] = back[..] {
            let fused = match self.ops[j] {
                JLt(a, b, _) => Some(LLt(a, b, 0)),
                JLe(a, b, _) => Some(LLe(a, b, 0)),
                JGt(a, b, _) => Some(LGt(a, b, 0)),
                JGe(a, b, _) => Some(LGe(a, b, 0)),
                JNe(a, b, _) => Some(LNe(a, b, 0)),
                JSNe(a, b, _) => Some(LSNe(a, b, 0)),
                JLtI(a, n, _) => Some(LLtI(a, n, 0)),
                JLeI(a, n, _) => Some(LLeI(a, n, 0)),
                JGtI(a, n, _) => Some(LGtI(a, n, 0)),
                JGeI(a, n, _) => Some(LGeI(a, n, 0)),
                JT(a, _) => Some(LT(a, 0)),
                JNeNull(a, _) => Some(LNeNull(a, 0)),
                _ => None,
            };
            if let Some(op) = fused.filter(|_| j + 1 == self.here() && top as i64 - j as i64 - 1 >= i16::MIN as i64) {
                self.ops[j] = op;
                self.patch_to(j, top);
                self.patch_all(done);
                return;
            }
        }
        self.patch_all(done);
        let end = self.emit(Op::Jmp(0));
        self.patch_all(back);
        self.jump_back(top);
        self.patch(end);
    }
    fn jump_back(&mut self, to: usize) {
        let j = self.emit(Op::Loop(0));
        self.patch_to(j, to);
    }
    fn reg(&mut self) -> R {
        self.regs_n(1)
    }
    /// Registers next to each other.
    fn regs_n(&mut self, n: usize) -> R {
        let r = self.next;
        self.next = self.next.checked_add(n as R).filter(|&n| n < 60000).expect("function needs too many registers");
        self.max = self.max.max(self.next);
        r
    }
    fn constant(&mut self, v: Value) -> u32 {
        if let Some(&i) = self.const_map.get(&v.0) {
            return i;
        }
        let i = self.consts.len() as u32;
        self.consts.push(v);
        self.const_map.insert(v.0, i);
        i
    }
    /// The name as a constant: a string, a symbol or a number.
    fn key_const(&mut self, k: Key) -> u32 {
        let v = if k.is_index() { Value::int(k.as_index() as i32) } else { self.core.atoms.list[k.0 as usize] };
        self.constant(v)
    }
    fn load_key(&mut self, k: Key, d: R) {
        let c = self.key_const(k);
        self.emit(Op::Const(d, c));
    }
    fn site(&mut self, k: Key, how: How) -> u16 {
        // A function has room for 65535 places. Past half of them (code a compiler wrote, as a rule),
        // the accesses of one name share a place: they just remember less well. Only accesses of one
        // kind share: what a read remembers (where a property is) is not what a write may go by
        // (that it may be written there), nor what holds of a property what holds of a variable.
        if self.sites.len() >= u16::MAX as usize / 2 {
            let shared = (k.0 as u64) << 8 | how as u64;
            if let Some(&i) = self.shared_sites.get(&shared) {
                return i;
            }
            assert!(self.sites.len() < u16::MAX as usize, "function uses too many properties");
            self.shared_sites.insert(shared, self.sites.len() as u16);
        }
        self.sites.push(Site::new(k));
        self.sites.len() as u16 - 1
    }
    /// The register that expressions store in when it is asked for, or a new one.
    fn to(&mut self, d: Option<R>) -> R {
        d.unwrap_or_else(|| self.reg())
    }

    // Variables.

    fn enter(&mut self, scope: ScopeId) -> (ScopeId, R, R) {
        let old = (self.scope, self.env, self.next);
        self.scope = scope;
        let p = self.program.clone();
        let s = &p.scopes[scope as usize];
        if has_env(s) {
            let r = self.reg();
            self.emit(Op::NewEnv(r, self.env, s.cells as u16));
            self.envs.insert(scope, r);
            self.env = r;
        }
        for (i, d) in s.vars.iter().enumerate() {
            if d.slot.is_none() {
                let r = self.reg();
                self.regs.insert((scope, i as u32), r);
                if d.early {
                    self.emit(Op::Empty(r));
                }
            }
        }
        for f in &s.funcs {
            let r = self.closure(f, None);
            self.init_var(*f.name.get().unwrap_or(&Key::NONE), r);
        }
        old
    }
    fn leave(&mut self, old: (ScopeId, R, R)) {
        (self.scope, self.env, self.next) = old;
    }

    /// Find a variable. Also gives the objects of `with`, and of variables that an `eval` made,
    /// that have to be asked first; the flag tells the former.
    fn find(&mut self, name: Key) -> (Var, Vec<(Loc, bool)>) {
        let mut asks = Vec::new();
        let mut prog = self.program.clone();
        let mut at = Some(self.scope);
        // The function being compiled ends where its scope does.
        let mut inside = true;
        let mut hops = 0;
        loop {
            while let Some(i) = at {
                let s = &prog.scopes[i as usize];
                let hidden = |k: Kind| s.kind == ScopeKind::Eval && !s.strict && matches!(k, Kind::Var | Kind::Func);
                let loc = |v: u32, slot: Option<u32>| match slot {
                    _ if s.kind == ScopeKind::Script => Loc::Global,
                    Some(n) if inside => Loc::Env(self.envs[&i], n as u16),
                    Some(n) => Loc::Up(hops, n as u16),
                    None if inside => Loc::Reg(self.regs[&(i, v)]),
                    // Something no closure was seen to use; an eval would have put it in a cell.
                    None => Loc::Global,
                };
                if let Some(&v) = s.map.get(&name) {
                    let d = &s.vars[v as usize];
                    if !hidden(d.kind) {
                        return (Var { loc: loc(v, d.slot), kind: d.kind, early: d.early }, asks);
                    }
                }
                if name.0 > a::STAR_DEFAULT.0 || name.0 < a::NEW_TARGET.0 {
                    if let Some(&v) = s.map.get(&a::WITH_OBJ) {
                        asks.push((loc(v, s.vars[v as usize].slot), s.kind == ScopeKind::With));
                    }
                }
                if has_env(s) && !inside {
                    hops += 1;
                }
                if inside && i == self.func.scope {
                    inside = false;
                }
                at = s.parent;
            }
            let Some((p, s)) = prog.outer.clone() else { break };
            prog = p;
            at = Some(s);
            inside = false;
        }
        (Var { loc: Loc::Global, kind: Kind::Var, early: false }, asks)
    }

    fn load(&mut self, loc: Loc, name: Key, check: bool, d: Option<R>) -> R {
        match loc {
            Loc::Reg(r) => {
                if check {
                    let k = self.key_const(name);
                    self.emit(Op::Check(r, k));
                }
                match d {
                    Some(d) if d != r => {
                        self.emit(Op::Move(d, r));
                        d
                    }
                    _ => r,
                }
            }
            Loc::Env(e, i) => {
                let d = self.to(d);
                self.emit(if check { Op::GetEnvC(d, e, i) } else { Op::GetEnv(d, e, i) });
                self.check_name(check, d, name);
                d
            }
            Loc::Up(h, i) => {
                let d = self.to(d);
                self.emit(if check { Op::GetUpC(d, h, i) } else { Op::GetUp(d, h, i) });
                self.check_name(check, d, name);
                d
            }
            Loc::Global => {
                let d = self.to(d);
                let s = self.site(name, How::Name);
                self.emit(Op::GetGlobal(d, s));
                d
            }
        }
    }
    /// The checking forms leave it to the next instruction to say which variable it was.
    fn check_name(&mut self, check: bool, d: R, name: Key) {
        if check {
            let k = self.key_const(name);
            self.emit(Op::Check(d, k));
        }
    }

    fn derived_this(&self, name: Key) -> bool {
        if name != a::THIS {
            return false;
        }
        // Is the function whose `this` it is a constructor that must call `super` first?
        let mut s = self.scope;
        loop {
            let sc = &self.program.scopes[s as usize];
            if sc.kind == ScopeKind::Func {
                return sc.map.contains_key(&a::CALLEE);
            }
            match sc.parent {
                Some(p) => s = p,
                None => return self.program.outer.is_some(),
            }
        }
    }

    fn read(&mut self, name: Key, pos: Pos, d: Option<R>, soft: bool) -> R {
        let (v, asks) = self.find(name);
        if name == a::UNDEFINED && matches!(v.loc, Loc::Global) && asks.is_empty() {
            let d = self.to(d);
            self.emit(Op::Undef(d));
            return d;
        }
        if v.kind == Kind::Import {
            let d = self.to(d);
            self.place(pos);
            let i = self.program.module.imports.iter().position(|i| i.local == name).unwrap_or(0);
            self.emit(Op::GetImport(d, i as u32));
            return d;
        }
        if matches!(v.loc, Loc::Global) && (name == a::THIS) {
            let d = self.to(d);
            let module = self.program.scopes[0].kind == ScopeKind::Module;
            self.emit(if module { Op::Undef(d) } else { Op::GlobalThis(d) });
            return d;
        }
        if matches!(v.loc, Loc::Global) && (name == a::NEW_TARGET) {
            let d = self.to(d);
            self.emit(Op::Undef(d));
            return d;
        }
        let d = if asks.is_empty() { d } else { Some(self.to(d)) };
        let ends = self.ask(&asks, name, |c, o, _| {
            let s = c.site(name, How::Get);
            c.place(pos);
            c.emit(Op::GetProp(d.unwrap(), o, s));
        });
        let r = if self.derived_this(name) {
            let r = self.load(v.loc, name, false, d);
            self.place(pos);
            self.emit(Op::CheckThis(r));
            r
        } else if soft && matches!(v.loc, Loc::Global) {
            let d = self.to(d);
            let s = self.site(name, How::Name);
            self.emit(Op::GetGlobalSoft(d, s));
            d
        } else {
            self.place(pos);
            self.load(v.loc, name, v.early, d)
        };
        self.patch_all(ends);
        r
    }

    /// Ask the objects that may have a variable; where one has it, do `then`, and jump away.
    fn ask(&mut self, asks: &[(Loc, bool)], name: Key, mut then: impl FnMut(&mut Self, R, bool)) -> Vec<usize> {
        let mut ends = Vec::new();
        for &(loc, with) in asks {
            let keep = self.next;
            let o = self.load(loc, a::WITH_OBJ, false, None);
            let t = self.reg();
            let k = self.site(name, How::Name);
            self.emit(Op::HasName(t, o, k));
            let no = self.emit(Op::JF(t, 0));
            then(self, o, with);
            ends.push(self.emit(Op::Jmp(0)));
            self.patch(no);
            self.next = keep;
        }
        ends
    }

    fn store(&mut self, loc: Loc, name: Key, r: R) {
        match loc {
            Loc::Reg(d) => {
                if d != r {
                    self.emit(Op::Move(d, r));
                }
            }
            Loc::Env(e, i) => {
                self.emit(Op::SetEnv(e, i, r));
            }
            Loc::Up(h, i) => {
                self.emit(Op::SetUp(h, i, r));
            }
            Loc::Global => {
                let s = self.site(name, How::SetName);
                self.emit(Op::SetGlobal(r, s));
            }
        }
    }

    /// Assign to a variable by name.
    fn write(&mut self, name: Key, pos: Pos, r: R) {
        let (v, asks) = self.find(name);
        let strict = self.func.strict;
        let ends = self.ask(&asks, name, |c, o, _| {
            let s = c.site(name, How::Set);
            c.emit(Op::SetProp(o, r, s));
        });
        self.place(pos);
        if matches!(v.kind, Kind::Const | Kind::Import) && !matches!(v.loc, Loc::Global) {
            if v.early {
                let keep = self.next;
                self.load(v.loc, name, true, None);
                self.next = keep;
            }
            self.throw_const();
        } else if v.kind == Kind::FuncName {
            // Its own name cannot be changed; only strict code is told.
            if strict {
                self.throw_const();
            }
        } else {
            if v.early && !matches!(v.loc, Loc::Global) {
                let keep = self.next;
                self.load(v.loc, name, true, None);
                self.next = keep;
            }
            self.place(pos);
            self.store(v.loc, name, r);
        }
        self.patch_all(ends);
    }
    fn throw_const(&mut self) {
        let k = self.core.intern_str("Assignment to constant variable.");
        let k = self.key_const(k);
        self.emit(Op::ThrowConst(k));
    }

    /// Give a variable its first value, where it is declared.
    fn init_var(&mut self, name: Key, r: R) {
        let (v, asks) = self.find(name);
        if matches!(v.loc, Loc::Global) && v.kind.lexical() {
            let k = self.key_const(name);
            self.emit(Op::InitLex(r, k));
            return;
        }
        if matches!(v.loc, Loc::Global) && !asks.is_empty() {
            // A variable that an eval declares in the function around it.
            let ends = self.ask(&asks, name, |c, o, _| {
                let s = c.site(name, How::Set);
                c.emit(Op::SetProp(o, r, s));
            });
            self.store(v.loc, name, r);
            self.patch_all(ends);
            return;
        }
        self.store(v.loc, name, r);
    }

    // Functions.

    fn closure(&mut self, f: &Rc<Func>, d: Option<R>) -> R {
        let d = self.to(d);
        self.funcs.push(Rc::new(Code::new(f.clone(), self.program.clone())));
        assert!(self.funcs.len() <= u16::MAX as usize, "too many functions in one");
        self.emit(Op::Closure(d, self.funcs.len() as u16 - 1, self.env));
        d
    }

    fn function(&mut self, f: &Rc<Func>) {
        let p = self.program.clone();
        let scope = &p.scopes[f.scope as usize];
        let is_main = matches!(f.kind, FuncKind::Script | FuncKind::Module | FuncKind::Eval);
        if is_main {
            let r = self.reg();
            self.emit(Op::Undef(r));
            self.result = Some(r);
        }
        // The scope that the closure was made in.
        let mut up = scope.parent;
        let mut prog = p.clone();
        let mut around = false;
        'out: loop {
            while let Some(i) = up {
                if has_env(&prog.scopes[i as usize]) {
                    around = true;
                    break 'out;
                }
                up = prog.scopes[i as usize].parent;
            }
            let Some((q, s)) = prog.outer.clone() else { break };
            prog = q;
            up = Some(s);
        }
        if around {
            self.env = self.reg();
            self.emit(Op::ClosureEnv(self.env));
        }
        if f.kind == FuncKind::Module {
            // The machine makes the scope before any module runs, so that they can see each other.
            self.env = self.reg();
            self.emit(Op::ClosureEnv(self.env));
            self.envs.insert(0, self.env);
        } else if has_env(scope) {
            let r = self.reg();
            self.emit(Op::NewEnv(r, self.env, scope.cells as u16));
            self.envs.insert(f.scope, r);
            self.env = r;
        }
        self.function_vars(f, scope);
        // Parameters.
        for (i, e) in f.params.iter().enumerate() {
            let r = 1 + i as R;
            if let Some(d) = &e.default {
                let j = self.emit(Op::JNotUndef(r, 0));
                self.named(d, &e.pat, Some(r));
                self.patch(j);
            }
            match &e.pat {
                Pat::Name(n, _) => {
                    let (v, _) = self.find(*n);
                    if !matches!(v.loc, Loc::Reg(x) if x == r) {
                        self.store(v.loc, *n, r);
                    }
                }
                p => self.bind(p, r, true),
            }
        }
        if let Some(p) = &f.rest {
            self.keeps_args = true;
            let keep = self.next;
            let r = self.reg();
            self.emit(Op::MakeRest(r, f.params.len() as u16));
            self.bind(p, r, true);
            self.next = keep;
        }
        if f.body_scope != f.scope {
            self.body_scope(f);
        }
        if f.is_gen {
            self.emit(Op::GenStart);
        }
        if !is_main {
            for g in &p.scopes[f.body_scope as usize].funcs {
                let keep = self.next;
                let r = self.closure(g, None);
                self.init_var(*g.name.get().unwrap_or(&Key::NONE), r);
                self.next = keep;
            }
        }
        if let Some(e) = &f.value {
            let r = self.expr(e, None);
            self.emit(Op::Ret(r));
            return;
        }
        for s in &f.body {
            self.stmt(s);
        }
        match self.result {
            Some(r) => {
                self.emit(Op::Ret(r));
            }
            None if f.kind == FuncKind::DerivedCtor => {
                let r = self.reg();
                self.emit(Op::Undef(r));
                self.return_derived(r);
            }
            None => {
                self.emit(Op::RetUndef);
            }
        }
    }

    /// Set up the variables of a function: parameters, `this` and its like, and the rest.
    fn function_vars(&mut self, f: &Rc<Func>, scope: &Scope) {
        let main = matches!(f.kind, FuncKind::Script | FuncKind::Eval | FuncKind::Module);
        if f.kind == FuncKind::Script {
            return;
        }
        for (i, d) in scope.vars.iter().enumerate() {
            let i = i as u32;
            match d.kind {
                Kind::Param => {
                    // Its register is where the argument is, if it is a plain parameter.
                    let at = f.params.iter().rposition(|e| matches!(e.pat, Pat::Name(n, _) if n == d.name));
                    if d.slot.is_none() {
                        let r = match at {
                            Some(p) if !d.early => 1 + p as R,
                            _ => self.reg(),
                        };
                        self.regs.insert((f.scope, i), r);
                        if d.early {
                            self.emit(Op::Empty(r));
                        }
                    }
                }
                Kind::Pseudo | Kind::FuncName => {
                    let r = if d.name == a::THIS { 0 } else { self.reg() };
                    match d.name {
                        a::THIS => {
                            if !f.strict && !main {
                                // Done by the machine as it starts the call.
                                self.coerce_this = true;
                            }
                            if f.kind == FuncKind::DerivedCtor {
                                self.emit(Op::Empty(0));
                            }
                        }
                        a::ARGUMENTS => {
                            self.keeps_args = true;
                            self.emit(Op::MakeArgs(r, self.env));
                        }
                        a::NEW_TARGET => {
                            self.emit(Op::NewTarget(r));
                        }
                        a::HOME => {
                            self.emit(Op::Callee(r));
                            // The home object is looked up from the function when it is needed.
                        }
                        a::WITH_OBJ => {
                            self.emit(Op::NullProto(r));
                        }
                        a::FIELDS => {
                            self.emit(Op::Undef(r));
                        }
                        _ => {
                            self.emit(Op::Callee(r));
                        }
                    }
                    match d.slot {
                        Some(n) => {
                            self.emit(Op::SetEnv(self.env, n as u16, r));
                        }
                        None => {
                            self.regs.insert((f.scope, i), r);
                        }
                    }
                }
                k => {
                    let hidden = f.kind == FuncKind::Eval && !f.strict && matches!(k, Kind::Var | Kind::Func);
                    if hidden || k == Kind::Import {
                        continue;
                    }
                    let is_args = d.name == a::ARGUMENTS && k == Kind::Var && !main && f.kind != FuncKind::Arrow;
                    if f.kind == FuncKind::Module && !k.lexical() {
                        continue;
                    }
                    let r = self.reg();
                    if is_args {
                        self.keeps_args = true;
                        self.emit(Op::MakeArgs(r, self.env));
                    } else if k.lexical() {
                        if d.early && d.slot.is_none() {
                            self.emit(Op::Empty(r));
                        }
                    } else {
                        self.undef(r);
                    }
                    match d.slot {
                        Some(n) if !k.lexical() => {
                            self.emit(Op::SetEnv(self.env, n as u16, r));
                        }
                        Some(_) => {}
                        None => {
                            self.regs.insert((f.scope, i), r);
                        }
                    }
                }
            }
        }
        if scope.writes && !scope.strict && scope.map.contains_key(&a::ARGUMENTS) && f.rest.is_none() && f.params.iter().all(|e| e.default.is_none() && matches!(e.pat, Pat::Name(..))) {
            let slots: Vec<u32> = f
                .params
                .iter()
                .enumerate()
                .map(|(i, e)| match e.pat {
                    // Of parameters with the same name, the last is the one.
                    Pat::Name(n, _) if !f.params[i + 1..].iter().any(|o| matches!(o.pat, Pat::Name(m, _) if m == n)) => scope.vars[scope.map[&n] as usize].slot.unwrap_or(u32::MAX),
                    _ => u32::MAX,
                })
                .collect();
            self.mapped = Some(slots);
        }
        if f.kind == FuncKind::Eval {
            // Its functions may go into the function around it.
            for g in &scope.funcs {
                let keep = self.next;
                let r = self.closure(g, None);
                self.init_var(*g.name.get().unwrap_or(&Key::NONE), r);
                self.next = keep;
            }
        }
    }

    /// The body has its own variables where the parameters have expressions in them.
    fn body_scope(&mut self, f: &Rc<Func>) {
        let p = self.program.clone();
        let s = &p.scopes[f.body_scope as usize];
        // Values of parameters that the body declares again.
        let mut same = Vec::new();
        for (i, d) in s.vars.iter().enumerate() {
            if d.kind == Kind::Var && p.scopes[f.scope as usize].map.contains_key(&d.name) {
                same.push((i as u32, self.read(d.name, 0, None, false)));
            }
        }
        self.scope = f.body_scope;
        if has_env(s) {
            let r = self.reg();
            self.emit(Op::NewEnv(r, self.env, s.cells as u16));
            self.envs.insert(f.body_scope, r);
            self.env = r;
        }
        for (i, d) in s.vars.iter().enumerate() {
            let r = self.reg();
            match same.iter().find(|x| x.0 == i as u32) {
                _ if d.kind == Kind::Pseudo => {
                    self.emit(Op::NullProto(r));
                }
                Some(&(_, v)) => {
                    self.emit(Op::Move(r, v));
                }
                None if d.kind.lexical() => {
                    self.emit(Op::Empty(r));
                }
                None => {
                    self.emit(Op::Undef(r));
                }
            }
            match d.slot {
                Some(n) => {
                    if !d.kind.lexical() {
                        self.emit(Op::SetEnv(self.env, n as u16, r));
                    }
                }
                None => {
                    self.regs.insert((f.body_scope, i as u32), r);
                }
            }
        }
    }

    // Patterns.

    /// Take a value apart into variables. `init`: they are being declared.
    fn bind(&mut self, p: &Pat, r: R, init: bool) {
        let keep = self.next;
        match p {
            Pat::Name(n, pos) => {
                if init { self.init_var(*n, r) } else { self.write(*n, *pos, r) }
            }
            Pat::Expr(e) => {
                let t = self.target(e);
                self.assign_to(e, &t, r);
            }
            Pat::Array(list, rest, pos) => self.bind_array(list, rest.as_deref(), *pos, r, init),
            Pat::Object(list, rest, pos) => {
                self.place(*pos);
                self.emit(Op::ThrowNullish(r));
                // The keys taken, for the rest to leave out.
                let taken = rest.as_ref().map(|_| {
                    let t = self.reg();
                    self.emit(Op::Array(t, 0));
                    t
                });
                for (k, e) in list {
                    let keep = self.next;
                    let key = match k {
                        PropKey::Computed(e) => {
                            let k = self.expr_temp(e);
                            self.emit(Op::ToKey(k, k));
                            Some(k)
                        }
                        _ => None,
                    };
                    if let Some(t) = taken {
                        let n = match (k, key) {
                            (_, Some(k)) => k,
                            (PropKey::Name(n), _) => {
                                let r = self.reg();
                                self.load_key(*n, r);
                                r
                            }
                            _ => continue,
                        };
                        self.emit(Op::Push(t, n));
                    }
                    let target = self.elem_target(&e.pat, init);
                    let v = self.reg();
                    self.place(*pos);
                    match (k, key) {
                        (_, Some(k)) => {
                            self.emit(Op::GetElem(v, r, k));
                        }
                        (PropKey::Name(n), _) => self.get_prop(v, r, *n),
                        _ => {}
                    }
                    self.bind_elem(e, v, target, init);
                    self.next = keep;
                }
                if let (Some(rest), Some(t)) = (rest, taken) {
                    let target = self.elem_target(rest, init);
                    let v = self.reg();
                    self.emit(Op::CopyRest(v, r, t));
                    match (&**rest, target) {
                        (Pat::Expr(e), Some(t)) => self.assign_to(e, &t, v),
                        (p, _) => self.bind(p, v, init),
                    }
                }
            }
        }
        self.next = keep;
    }
    /// What an element is assigned to is evaluated before its value.
    fn elem_target(&mut self, p: &Pat, init: bool) -> Option<Target> {
        match p {
            Pat::Expr(e) if !init => Some(self.target(e)),
            _ => None,
        }
    }
    fn bind_elem(&mut self, e: &Elem, v: R, target: Option<Target>, init: bool) {
        if let Some(d) = &e.default {
            let j = self.emit(Op::JNotUndef(v, 0));
            self.named(d, &e.pat, Some(v));
            self.patch(j);
        }
        match (&e.pat, target) {
            (Pat::Expr(x), Some(t)) => self.assign_to(x, &t, v),
            (p, _) => self.bind(p, v, init),
        }
    }
    fn bind_array(&mut self, list: &[Option<Elem>], rest: Option<&Pat>, pos: Pos, r: R, init: bool) {
        let it = self.regs_n(3);
        self.place(pos);
        self.emit(Op::Iter(it, r));
        let from = self.here();
        for e in list {
            let keep = self.next;
            let target = e.as_ref().and_then(|e| self.elem_target(&e.pat, init));
            let v = self.reg();
            self.place(pos);
            self.emit(Op::IterNext(v, it));
            if let Some(e) = e {
                self.bind_elem(e, v, target, init);
            }
            self.next = keep;
        }
        if let Some(p) = rest {
            let target = self.elem_target(p, init);
            let v = self.reg();
            self.emit(Op::IterRest(v, it));
            match (p, target) {
                (Pat::Expr(x), Some(t)) => self.assign_to(x, &t, v),
                (p, _) => self.bind(p, v, init),
            }
        }
        let to = self.here();
        self.emit(Op::IterClose(it));
        // If anything went wrong but the iterator itself, it is closed.
        let over = self.emit(Op::Jmp(0));
        let x = self.reg();
        self.handler(from, to, x, false);
        self.emit(Op::IterCloseQuiet(it, x));
        self.emit(Op::Throw(x));
        self.patch(over);
    }
    fn handler(&mut self, from: usize, to: usize, reg: R, user: bool) {
        if from < to {
            self.handlers.push(Handler { from: from as u32, to: to as u32, target: self.here() as u32, reg, user });
        }
    }

    // Statements.

    fn block(&mut self, b: &Block) {
        let old = self.enter(b.scope);
        for s in &b.body {
            self.stmt(s);
        }
        self.leave(old);
    }

    fn stmt(&mut self, s: &Stmt) {
        let keep = self.next;
        let labels = std::mem::take(&mut self.labels);
        match s {
            Stmt::Empty => {}
            Stmt::Expr(e) => {
                match self.result {
                    Some(r) => {
                        // Not into the result at once: the expression may throw or read it.
                        let v = self.expr(e, None);
                        self.emit(Op::Move(r, v));
                    }
                    None => self.effect(e),
                }
            }
            Stmt::Var(kind, list) => {
                for (p, init) in list {
                    let keep = self.next;
                    match (p, init) {
                        (Pat::Name(n, pos), Some(e)) => {
                            if *kind == VarKind::Var {
                                if let Some(own) = self.own_reg(*n).filter(|_| !matches!(e, Expr::Class(_))) {
                                    self.named(e, p, Some(own));
                                    self.next = keep;
                                    continue;
                                }
                                let r = self.named(e, p, None);
                                let (v, asks) = self.find(*n);
                                if asks.is_empty() && !matches!(v.loc, Loc::Global) { self.init_var(*n, r) } else { self.write(*n, *pos, r) }
                            } else {
                                // Straight into its register, unless the expression might look at it.
                                let (v, _) = self.find(*n);
                                let d = match v.loc {
                                    Loc::Reg(d) if !v.early => Some(d),
                                    _ => None,
                                };
                                let r = self.named(e, p, d);
                                self.init_var(*n, r);
                            }
                        }
                        (Pat::Name(n, _), None) => {
                            if *kind != VarKind::Var {
                                let r = self.reg();
                                self.emit(Op::Undef(r));
                                self.init_var(*n, r);
                            }
                        }
                        (p, Some(e)) => {
                            let r = self.expr(e, None);
                            self.bind(p, r, *kind != VarKind::Var);
                        }
                        _ => {}
                    }
                    self.next = keep;
                }
            }
            Stmt::Func(f, copy) => {
                if *copy {
                    // Out of its block, into the variable of the function.
                    let name = *f.name.get().unwrap_or(&Key::NONE);
                    let r = self.read(name, 0, None, false);
                    let mut s = self.scope;
                    let p = self.program.clone();
                    loop {
                        let sc = &p.scopes[s as usize];
                        if sc.is_func() || sc.kind == ScopeKind::Body {
                            break;
                        }
                        s = sc.parent.unwrap_or(0);
                    }
                    let old = std::mem::replace(&mut self.scope, s);
                    self.write(name, 0, r);
                    self.scope = old;
                }
            }
            Stmt::Class(c) => {
                let r = self.class(c, None, None);
                self.init_var(c.name.unwrap_or(Key::NONE), r);
            }
            Stmt::Return(e, pos) => {
                let mut r = match e {
                    Some(e) => self.expr(e, None),
                    None => {
                        let r = self.reg();
                        self.emit(Op::Undef(r));
                        r
                    }
                };
                if e.is_some() && self.func.is_async && self.func.is_gen {
                    self.place(*pos);
                    let d = self.reg();
                    self.emit(Op::Await(d, r));
                    r = d;
                }
                self.exit(Exit::Return, r);
            }
            Stmt::If(c, yes, no) => {
                let mut f = Vec::new();
                self.jump_unless(c, &mut f);
                self.next = keep;
                self.stmt(yes);
                if let Some(no) = no {
                    let end = self.emit(Op::Jmp(0));
                    self.patch_all(f);
                    self.stmt(no);
                    self.patch(end);
                } else {
                    self.patch_all(f);
                }
            }
            Stmt::While(c, body) => {
                self.push_loop(labels);
                // The test stands at the end too, to save a jump each time round.
                let mut out = Vec::new();
                self.jump_unless(c, &mut out);
                self.next = keep;
                let top = self.here();
                self.stmt(body);
                self.continue_here();
                let mut back = Vec::new();
                let mut done = Vec::new();
                self.jump_test(c, true, &mut back, &mut done);
                self.turn(top, back, done);
                self.patch_all(out);
                self.pop_target();
            }
            Stmt::DoWhile(body, c) => {
                self.push_loop(labels);
                let top = self.here();
                self.stmt(body);
                self.continue_here();
                let mut back = Vec::new();
                let mut done = Vec::new();
                self.jump_test(c, true, &mut back, &mut done);
                self.turn(top, back, done);
                self.pop_target();
            }
            Stmt::For { scope, init, test, step, body } => self.for_loop(*scope, init.as_deref(), test.as_ref(), step.as_ref(), body, labels),
            Stmt::ForIn { scope, kind, pat, init, of, body, pos } => {
                if let (Some(e), Pat::Name(n, p)) = (init, pat) {
                    let r = self.named(e, pat, None);
                    self.write(*n, *p, r);
                }
                let r = self.head(*scope, of);
                let it = self.regs_n(2);
                self.place(*pos);
                self.emit(Op::ForIn(it, r));
                self.push_loop(labels);
                let first = self.emit(Op::Jmp(0));
                let top = self.here();
                let old = self.enter(*scope);
                let v = self.reg();
                // The key was put here by the step.
                self.emit(Op::Move(v, it + 1));
                self.bind_loop(*kind, pat, v);
                self.stmt(body);
                self.leave(old);
                self.continue_here();
                self.patch(first);
                self.next = it + 2;
                self.max = self.max.max(self.next);
                let step = self.emit(Op::ForInNext(it, it + 1, 0));
                self.jump_back(top);
                self.patch(step);
                self.pop_target();
            }
            Stmt::ForOf { scope, kind, pat, of, body, wait, pos } => self.for_of(*scope, *kind, pat, of, body, *wait, *pos, labels),
            Stmt::Break(l) => {
                let r = self.reg();
                self.exit(Exit::Break(*l), r);
            }
            Stmt::Continue(l) => {
                let r = self.reg();
                self.exit(Exit::Continue(*l), r);
            }
            Stmt::Throw(e, pos) => {
                let r = self.expr(e, None);
                self.place(*pos);
                self.emit(Op::Throw(r));
            }
            Stmt::Try(b, catch, finally) => self.try_stmt(b, catch.as_ref(), finally.as_ref()),
            Stmt::Switch(v, scope, cases) => {
                let r = self.expr_temp(v);
                let old = self.enter(*scope);
                self.ctl.push(Ctl::Target { labels, is_loop: false, plain: true, breaks: Vec::new(), continues: Vec::new() });
                let mut jumps = Vec::new();
                for (t, _) in cases {
                    let keep = self.next;
                    if let Some(t) = t {
                        let j = match small(t) {
                            Some(n) if !self.plain => self.emit(Op::JSEqI(r, n, 0)),
                            _ => {
                                let c = self.expr(t, None);
                                if self.plain {
                                    let d = self.reg();
                                    self.emit(Op::SEq(d, r, c));
                                    self.emit(Op::JT(d, 0))
                                } else {
                                    self.emit(Op::JSEq(r, c, 0))
                                }
                            }
                        };
                        jumps.push(Some(j));
                    } else {
                        jumps.push(None);
                    }
                    self.next = keep;
                }
                let other = self.emit(Op::Jmp(0));
                let mut has_default = false;
                for ((_, body), j) in cases.iter().zip(jumps) {
                    match j {
                        Some(j) => self.patch(j),
                        None => {
                            has_default = true;
                            self.patch(other);
                        }
                    }
                    for s in body {
                        self.stmt(s);
                    }
                }
                if !has_default {
                    self.patch(other);
                }
                self.pop_target();
                self.leave(old);
            }
            Stmt::Block(b) => self.block(b),
            Stmt::Labeled(names, s) => {
                if matches!(**s, Stmt::For { .. } | Stmt::ForIn { .. } | Stmt::ForOf { .. } | Stmt::While(..) | Stmt::DoWhile(..)) {
                    self.labels = names.clone();
                    self.stmt(s);
                } else {
                    self.ctl.push(Ctl::Target { labels: names.clone(), is_loop: false, plain: false, breaks: Vec::new(), continues: Vec::new() });
                    self.stmt(s);
                    self.pop_target();
                }
            }
            Stmt::With(o, scope, body, pos) => {
                let r = self.expr(o, None);
                self.place(*pos);
                let t = self.reg();
                self.emit(Op::ToObj(t, r));
                let old = self.enter(*scope);
                let (v, _) = self.find(a::WITH_OBJ);
                self.store(v.loc, a::WITH_OBJ, t);
                self.stmt(body);
                self.leave(old);
            }
            Stmt::Field(key, value) => {
                let this = self.read(a::THIS, 0, None, false);
                match key {
                    PropKey::Name(n) => {
                        let v = self.field_value(value.as_ref(), Some(*n));
                        let s = self.site(*n, How::Define);
                        self.emit(Op::DefProp(this, v, s));
                    }
                    PropKey::Private(n) => {
                        let v = self.field_value(value.as_ref(), Some(*n));
                        let k = self.read(*n, 0, None, false);
                        self.emit(Op::DefPrivate(this, k, v));
                    }
                    PropKey::Computed(Expr::Var(var, _)) => {
                        let k = self.read(*var, 0, None, false);
                        let v = self.field_value(value.as_ref(), None);
                        if value.as_ref().is_some_and(nameless) {
                            self.emit(Op::SetName(v, k, 0));
                        }
                        self.emit(Op::DefElem(this, k, v));
                    }
                    PropKey::Computed(_) => {}
                }
            }
            Stmt::PrivateMember(kind, name, var) => {
                let this = self.read(a::THIS, 0, None, false);
                let k = self.read(*name, 0, None, false);
                let f = self.read(*var, 0, None, false);
                self.emit(match kind {
                    MemberKind::Get => Op::DefPrivateGet(this, k, f),
                    MemberKind::Set => Op::DefPrivateSet(this, k, f),
                    _ => Op::DefPrivateMethod(this, k, f),
                });
            }
        }
        self.next = keep;
    }

    fn field_value(&mut self, e: Option<&Expr>, name: Option<Key>) -> R {
        match (e, name) {
            (Some(e), Some(n)) => self.named(e, &Pat::Name(n, 0), None),
            (Some(e), None) => self.expr(e, None),
            _ => {
                let r = self.reg();
                self.emit(Op::Undef(r));
                r
            }
        }
    }

    fn push_loop(&mut self, labels: Vec<Key>) {
        self.ctl.push(Ctl::Target { labels, is_loop: true, plain: true, breaks: Vec::new(), continues: Vec::new() });
    }
    fn continue_here(&mut self) {
        if let Some(Ctl::Target { continues, .. }) = self.ctl.last_mut() {
            let l = std::mem::take(continues);
            self.patch_all(l);
        }
    }
    fn pop_target(&mut self) {
        if let Some(Ctl::Target { breaks, continues, .. }) = self.ctl.pop() {
            debug_assert!(continues.is_empty());
            self.patch_all(breaks);
        }
    }

    /// Leave statements by `break`, `continue` or `return`, seeing to iterators and `finally`
    /// on the way.
    fn exit(&mut self, e: Exit, r: R) {
        let mut i = self.ctl.len();
        // While the code that leaves is written, what has been left is not around it.
        let mut held = Vec::new();
        while i > 0 {
            i -= 1;
            match &mut self.ctl[i] {
                Ctl::Target { labels, is_loop, plain, breaks, continues } => {
                    let hit = match &e {
                        Exit::Break(None) => *plain,
                        Exit::Break(Some(l)) => labels.contains(l),
                        Exit::Continue(None) => *is_loop,
                        Exit::Continue(Some(l)) => *is_loop && labels.contains(l),
                        Exit::Return => false,
                    };
                    if hit {
                        let at = self.ops.len();
                        if matches!(e, Exit::Break(_)) { breaks.push(at) } else { continues.push(at) }
                        self.emit(Op::Jmp(0));
                        break;
                    }
                }
                Ctl::Iter { reg, is_async } => {
                    let (reg, is_async) = (*reg, *is_async);
                    // Continuing the loop that the iterator is of does not leave it.
                    let own = i > 0 && matches!(&self.ctl[i - 1], Ctl::Target { labels, is_loop: true, .. } if match &e {
                        Exit::Continue(None) => true,
                        Exit::Continue(Some(l)) => labels.contains(l),
                        _ => false,
                    });
                    if !own {
                        let from = self.here();
                        self.close_iter(reg, is_async);
                        held.push((from, self.here()));
                    }
                }
                Ctl::Finally { kind, value, exits, jumps } => {
                    let (kind, value) = (*kind, *value);
                    let n = match exits.iter().position(|x| *x == e) {
                        Some(n) => n,
                        None => {
                            exits.push(e.clone());
                            exits.len() - 1
                        }
                    };
                    let at = self.ops.len() + 1 + (e == Exit::Return && value != r) as usize;
                    jumps.push(at);
                    if e == Exit::Return && value != r {
                        self.emit(Op::Move(value, r));
                    }
                    self.emit(Op::Int(kind, n as i32 + 2));
                    self.emit(Op::Jmp(0));
                    break;
                }
            }
            if i == 0 && e == Exit::Return {
                self.return_value(r);
            }
        }
        if self.ctl.is_empty() && e == Exit::Return {
            self.return_value(r);
        }
        // An error while closing an iterator must not close it again.
        self.gaps.extend(held);
    }
    fn return_value(&mut self, r: R) {
        if self.func.kind == FuncKind::DerivedCtor { self.return_derived(r) } else {
            self.emit(Op::Ret(r));
        }
    }
    fn return_derived(&mut self, r: R) {
        let (v, _) = self.find(a::THIS);
        let t = if matches!(v.loc, Loc::Global) {
            let t = self.reg();
            self.emit(Op::Empty(t));
            t
        } else {
            self.load(v.loc, a::THIS, false, None)
        };
        self.emit(Op::RetDerived(r, t));
    }
    fn close_iter(&mut self, it: R, is_async: bool) {
        if is_async {
            let t = self.regs_n(2);
            self.emit(Op::AsyncClose(t, it));
            let j = self.emit(Op::JUndef(t, 0));
            self.emit(Op::Await(t + 1, t));
            self.emit(Op::CheckObj(t + 1));
            self.patch(j);
        } else {
            self.emit(Op::IterClose(it));
        }
    }

    /// The object of `for (x of object)`, evaluated where the variables are not usable yet.
    fn head(&mut self, scope: ScopeId, of: &Expr) -> R {
        let p = self.program.clone();
        if p.scopes[scope as usize].vars.iter().any(|d| d.early) {
            let r = self.regs_n(4);
            let old = self.enter(scope);
            self.expr(of, Some(r));
            self.leave(old);
            self.next = r + 1;
            return r;
        }
        // Inner functions in it do not count on the scope: none of its variables were used early.
        let r = self.reg();
        let old = std::mem::replace(&mut self.scope, scope);
        let had = has_env(&p.scopes[scope as usize]);
        if had {
            let l = self.enter(scope);
            self.expr(of, Some(r));
            self.leave(l);
        } else {
            self.expr(of, Some(r));
        }
        self.scope = old;
        r
    }
    fn bind_loop(&mut self, kind: Option<VarKind>, p: &Pat, v: R) {
        self.bind(p, v, matches!(kind, Some(VarKind::Let | VarKind::Const)));
    }

    fn for_loop(&mut self, scope: ScopeId, init: Option<&Stmt>, test: Option<&Expr>, step: Option<&Expr>, body: &Stmt, labels: Vec<Key>) {
        let old = self.enter(scope);
        if let Some(s) = init {
            let result = if matches!(s, Stmt::Expr(_)) { self.result.take() } else { None };
            self.stmt(s);
            self.result = self.result.or(result);
        }
        let p = self.program.clone();
        // Closures keep the variables of their time round the loop.
        let fresh = has_env(&p.scopes[scope as usize]) && matches!(init, Some(Stmt::Var(VarKind::Let, _)));
        let keep = self.next;
        self.push_loop(labels);
        let mut out = Vec::new();
        if let Some(t) = test {
            self.jump_unless(t, &mut out);
            self.next = keep;
        }
        let top = self.here();
        self.stmt(body);
        self.continue_here();
        if fresh {
            self.emit(Op::CopyEnv(self.env, self.env));
        }
        if let Some(s) = step {
            self.effect(s);
            self.next = keep;
        }
        match test {
            Some(t) => {
                let mut back = Vec::new();
                let mut done = Vec::new();
                self.jump_test(t, true, &mut back, &mut done);
                self.next = keep;
                self.turn(top, back, done);
            }
            None => self.jump_back(top),
        }
        self.patch_all(out);
        self.pop_target();
        self.leave(old);
    }

    #[allow(clippy::too_many_arguments)]
    fn for_of(&mut self, scope: ScopeId, kind: Option<VarKind>, pat: &Pat, of: &Expr, body: &Stmt, wait: bool, pos: Pos, labels: Vec<Key>) {
        let r = self.head(scope, of);
        let it = self.regs_n(4);
        self.place(pos);
        self.emit(if wait { Op::AsyncIter(it, r) } else { Op::Iter(it, r) });
        self.push_loop(labels);
        let first = self.emit(Op::Jmp(0));
        let top = self.here();
        self.ctl.push(Ctl::Iter { reg: it, is_async: wait });
        let gaps = self.gaps.len();
        let from = self.here();
        let old = self.enter(scope);
        let v = self.reg();
        self.emit(Op::Move(v, it + 3));
        self.bind_loop(kind, pat, v);
        self.stmt(body);
        self.leave(old);
        let to = self.here();
        self.ctl.pop();
        self.continue_here();
        self.patch(first);
        self.place(pos);
        let step = if wait {
            let t = self.reg();
            self.emit(Op::IterCall(t, it));
            self.emit(Op::Await(t, t));
            self.emit(Op::IterResult(it + 3, t, 0))
        } else {
            self.emit(Op::IterStep(it, it + 3, 0))
        };
        self.jump_back(top);
        // An exception in the body closes the iterator and goes on.
        let x = self.regs_n(3);
        let holes: Vec<(usize, usize)> = self.gaps.drain(gaps..).collect();
        let mut at = from;
        for &(a, b) in &holes {
            self.handler(at, a, x, false);
            at = b;
        }
        self.handler(at, to, x, false);
        self.gaps.extend(holes);
        if wait {
            // Awaiting `return()` must not hide the exception.
            let f = self.here();
            self.emit(Op::AsyncClose(x + 1, it));
            let j = self.emit(Op::JUndef(x + 1, 0));
            self.emit(Op::Await(x + 1, x + 1));
            self.patch(j);
            let t = self.here();
            self.emit(Op::Throw(x));
            self.handler(f, t, x + 1, false);
        } else {
            self.emit(Op::IterCloseQuiet(it, x));
        }
        self.emit(Op::Throw(x));
        self.patch(step);
        self.pop_target();
    }

    fn try_stmt(&mut self, b: &Block, catch: Option<&(ScopeId, Option<Pat>, Block)>, finally: Option<&Block>) {
        let regs = self.regs_n(2);
        let (kind, value) = (regs, regs + 1);
        if finally.is_some() {
            self.ctl.push(Ctl::Finally { kind, value, exits: Vec::new(), jumps: Vec::new() });
        }
        let gaps = self.gaps.len();
        let from = self.here();
        self.block(b);
        let to = self.here();
        if let Some((scope, pat, body)) = catch {
            let over = self.emit(Op::Jmp(0));
            let x = self.reg();
            let holes: Vec<(usize, usize)> = self.gaps[gaps..].to_vec();
            let _ = holes;
            self.handler(from, to, x, true);
            let old = self.enter(*scope);
            if let Some(p) = pat {
                self.bind(p, x, true);
            }
            self.block(body);
            self.leave(old);
            self.patch(over);
        }
        let Some(f) = finally else { return };
        let end = self.here();
        self.emit(Op::Int(kind, 0));
        let normal = self.emit(Op::Jmp(0));
        let Some(Ctl::Finally { exits, jumps, .. }) = self.ctl.pop() else { return };
        // An exception: do the finally, then go on throwing.
        self.handler(from, end, value, false);
        self.emit(Op::Int(kind, 1));
        self.patch(normal);
        self.patch_all(jumps);
        let result = self.result.take();
        self.block(f);
        self.result = result;
        let keep = self.next;
        let skip = self.reg();
        let t = self.reg();
        self.emit(Op::Int(skip, 1));
        self.emit(Op::SEq(t, kind, skip));
        let j = self.emit(Op::JF(t, 0));
        self.emit(Op::Throw(value));
        self.patch(j);
        for (n, e) in exits.into_iter().enumerate() {
            self.emit(Op::Int(skip, n as i32 + 2));
            self.emit(Op::SEq(t, kind, skip));
            let j = self.emit(Op::JF(t, 0));
            self.exit(e, value);
            self.patch(j);
        }
        self.next = keep;
    }

    // Conditions.

    /// Jump if an expression is false; what is true goes on.
    fn jump_unless(&mut self, e: &Expr, out: &mut Vec<usize>) {
        let mut yes = Vec::new();
        self.jump_test(e, false, out, &mut yes);
        self.patch_all(yes);
    }

    /// Jump if the truth of an expression is `want`; else go on. `other` collects jumps for when
    /// it is not, made on the way.
    fn jump_test(&mut self, e: &Expr, want: bool, out: &mut Vec<usize>, other: &mut Vec<usize>) {
        let keep = self.next;
        match e {
            Expr::Unary(UnOp::Not, e, _) => return self.jump_test(e, !want, out, other),
            Expr::Log(op @ (LogOp::And | LogOp::Or), l, r) => {
                // The left alone decides if it is false for `and`, true for `or`.
                let decides = *op == LogOp::Or;
                if decides == want {
                    let mut on = Vec::new();
                    self.jump_test(l, want, out, &mut on);
                    self.patch_all(on);
                } else {
                    let mut on = Vec::new();
                    self.jump_test(l, !want, other, &mut on);
                    self.patch_all(on);
                }
                return self.jump_test(r, want, out, other);
            }
            Expr::Bool(b) => {
                if *b == want {
                    out.push(self.emit(Op::Jmp(0)));
                }
                return;
            }
            Expr::Bin(op @ (BinOp::Eq | BinOp::Ne), l, r, _) if matches!(**r, Expr::Null) => {
                let a = self.operand(l);
                out.push(self.emit(if (*op == BinOp::Eq) == want { Op::JEqNull(a, 0) } else { Op::JNeNull(a, 0) }));
                self.next = keep;
                return;
            }
            Expr::Bin(op, l, r, pos) if !self.plain => {
                use BinOp::*;
                if let (Lt | Le | Gt | Ge | SEq | SNe, Some(n)) = (*op, small(r)) {
                    let a = self.operand(l);
                    self.place(*pos);
                    let j = match (*op, want) {
                        (Lt, true) => self::Op::JLtI(a, n, 0),
                        (Lt, false) => self::Op::JNLtI(a, n, 0),
                        (Le, true) => self::Op::JLeI(a, n, 0),
                        (Le, false) => self::Op::JNLeI(a, n, 0),
                        (Gt, true) => self::Op::JGtI(a, n, 0),
                        (Gt, false) => self::Op::JNGtI(a, n, 0),
                        (Ge, true) => self::Op::JGeI(a, n, 0),
                        (Ge, false) => self::Op::JNGeI(a, n, 0),
                        (SEq, true) | (SNe, false) => self::Op::JSEqI(a, n, 0),
                        _ => self::Op::JSNeI(a, n, 0),
                    };
                    out.push(self.emit(j));
                    self.next = keep;
                    return;
                }
                if matches!(op, Lt | Le | Gt | Ge | SEq | SNe | Eq | Ne) {
                    let (a, b) = self.pair(l, r);
                    self.place(*pos);
                    let j = match (*op, want) {
                        (Lt, true) => self::Op::JLt(a, b, 0),
                        (Lt, false) => self::Op::JNLt(a, b, 0),
                        (Le, true) => self::Op::JLe(a, b, 0),
                        (Le, false) => self::Op::JNLe(a, b, 0),
                        (Gt, true) => self::Op::JGt(a, b, 0),
                        (Gt, false) => self::Op::JNGt(a, b, 0),
                        (Ge, true) => self::Op::JGe(a, b, 0),
                        (Ge, false) => self::Op::JNGe(a, b, 0),
                        (SEq, true) | (SNe, false) => self::Op::JSEq(a, b, 0),
                        (SNe, true) | (SEq, false) => self::Op::JSNe(a, b, 0),
                        (Eq, true) | (Ne, false) => self::Op::JEq(a, b, 0),
                        _ => self::Op::JNe(a, b, 0),
                    };
                    out.push(self.emit(j));
                    self.next = keep;
                    return;
                }
            }
            _ => {}
        }
        let r = self.expr(e, None);
        out.push(self.emit(if want { Op::JT(r, 0) } else { Op::JF(r, 0) }));
        self.next = keep;
    }

    // Expressions.

    /// Two operands. The first is put aside if the second could change it.
    fn pair(&mut self, l: &Expr, r: &Expr) -> (R, R) {
        let a = if stays(l, r) { self.operand(l) } else { self.expr_temp(l) };
        let b = self.operand(r);
        (a, b)
    }

    /// Evaluate what an instruction reads right away, or what `stays` has looked at: `++x` is
    /// then just the register of the variable.
    fn operand(&mut self, e: &Expr) -> R {
        if let Expr::Update(true, by, t, pos) = e {
            if let Expr::Var(n, _) = &**t {
                if let Some(own) = self.own_reg(*n) {
                    self.update(true, *by, t, *pos, None);
                    return own;
                }
            }
        }
        self.expr(e, None)
    }

    /// The register of a variable that is simply written to: no cell, no check, nobody to ask.
    fn own_reg(&mut self, n: Key) -> Option<R> {
        let (v, asks) = self.find(n);
        match v.loc {
            Loc::Reg(r) if asks.is_empty() && !v.early && !matches!(v.kind, Kind::Const | Kind::FuncName | Kind::Import) => Some(r),
            _ => None,
        }
    }

    /// `name = e`. Every expression puts its value in place with its last instruction, so a
    /// variable in a register can take it at once.
    fn assign_name(&mut self, n: Key, npos: Pos, e: &Expr, p: &Pat, d: Option<R>) {
        if let Some(own) = self.own_reg(n).filter(|_| !matches!(e, Expr::Class(_))) {
            self.named(e, p, Some(own));
            if let Some(d) = d.filter(|&d| d != own) {
                self.emit(Op::Move(d, own));
            }
            return;
        }
        let r = self.named(e, p, None);
        self.write(n, npos, r);
        if let Some(d) = d.filter(|&d| d != r) {
            self.emit(Op::Move(d, r));
        }
    }

    /// `target = e` where the target is not a name.
    fn assign_member(&mut self, t: &Expr, e: &Expr, pos: Pos, d: Option<R>) {
        let target = self.target_for(t, Keep::Over(e));
        let r = self.expr(e, None);
        self.place(pos);
        self.assign_to(t, &target, r);
        if let Some(d) = d {
            self.emit(Op::Move(d, r));
        }
    }

    /// `target op= e`.
    fn assign_op(&mut self, op: BinOp, t: &Expr, e: &Expr, pos: Pos, d: Option<R>) {
        if let Expr::Var(n, npos) = t {
            let l = self.read(*n, *npos, None, false);
            let l = if changes(e, *n) {
                let r = self.reg();
                self.emit(Op::Move(r, l));
                r
            } else {
                l
            };
            // Often it can be done in the register of the variable itself.
            let (v, asks) = self.find(*n);
            let own = match v.loc {
                Loc::Reg(r) if asks.is_empty() && !matches!(v.kind, Kind::Const | Kind::FuncName) => Some(r),
                _ => None,
            };
            let to = own.or(d).unwrap_or_else(|| self.reg());
            match small(e).and_then(|i| imm(op, to, l, i)) {
                Some(o) => {
                    self.place(pos);
                    self.emit(o);
                }
                None => {
                    let r = self.expr(e, None);
                    self.place(pos);
                    self.emit(bin(op, to, l, r));
                }
            }
            if own.is_none() {
                self.write(*n, *npos, to);
            } else if let Some(d) = d.filter(|&d| d != to) {
                self.emit(Op::Move(d, to));
            }
            return;
        }
        let target = self.target_for(t, Keep::Over(e));
        let l = self.reg();
        self.get_target(t, &target, l);
        let r = self.expr(e, None);
        self.place(pos);
        self.emit(bin(op, l, l, r));
        self.assign_to(t, &target, l);
        if let Some(d) = d {
            self.emit(Op::Move(d, l));
        }
    }

    /// Evaluate into a register that nothing else uses.
    fn expr_temp(&mut self, e: &Expr) -> R {
        let d = self.reg();
        self.expr(e, Some(d));
        self.next = d + 1;
        d
    }

    /// Evaluate for the effect only.
    fn effect(&mut self, e: &Expr) {
        let keep = self.next;
        match e {
            Expr::Update(_, by, t, pos) => {
                self.update(true, *by, t, *pos, None);
            }
            Expr::Seq(l) => l.iter().for_each(|e| self.effect(e)),
            Expr::Assign(p, v, pos) => match &**p {
                Pat::Name(n, npos) => self.assign_name(*n, *npos, v, p, None),
                Pat::Expr(t) => self.assign_member(t, v, *pos, None),
                _ => {
                    self.expr(e, None);
                }
            },
            Expr::AssignOp(op, t, v, pos) => self.assign_op(*op, t, v, *pos, None),
            _ => {
                self.expr(e, None);
            }
        }
        self.next = keep;
    }

    /// Evaluate what is assigned to a name; functions take the name.
    fn named(&mut self, e: &Expr, p: &Pat, d: Option<R>) -> R {
        if let Pat::Name(n, _) = p {
            let n = if *n == a::STAR_DEFAULT { a::DEFAULT } else { *n };
            match e {
                Expr::Func(f) if f.name.get().is_none() => {
                    let _ = f.name.set(n);
                }
                Expr::Class(c) if c.name.is_none() => return self.class(c, Some(n), d),
                _ => {}
            }
        }
        self.expr(e, d)
    }

    fn get_prop(&mut self, d: R, o: R, k: Key) {
        if k.is_index() {
            let r = self.reg();
            self.load_key(k, r);
            self.emit(Op::GetElem(d, o, r));
        } else {
            let s = self.site(k, How::Get);
            self.emit(if k == a::LENGTH { Op::GetLen(d, o, s) } else { Op::GetProp(d, o, s) });
        }
    }

    /// Evaluate. The value ends up in `d` if given, else in the register that comes back, which
    /// may be that of a variable.
    fn expr(&mut self, e: &Expr, d: Option<R>) -> R {
        // Temporaries end with the expression, but the result has to survive them.
        match e {
            Expr::Var(n, pos) => return self.read(*n, *pos, d, false),
            Expr::Seq(l) => {
                let (last, first) = l.split_last().unwrap();
                first.iter().for_each(|e| self.effect(e));
                return self.expr(last, d);
            }
            _ => {}
        }
        let d = self.to(d);
        let keep = self.next;
        self.expr_to(e, d);
        self.next = keep;
        d
    }

    fn expr_to(&mut self, e: &Expr, d: R) {
        match e {
            Expr::Num(n) => {
                let v = Value::num(*n);
                if v.is_int() {
                    self.emit(Op::Int(d, v.as_int()));
                } else {
                    let k = self.constant(v);
                    self.emit(Op::Const(d, k));
                }
            }
            Expr::Str(k) => {
                // As written, even where it looks like an index.
                let v = self.core.atoms.list[k.0 as usize];
                let c = self.constant(v);
                self.emit(Op::Const(d, c));
            }
            Expr::Big(s) => {
                let n = crate::bigint::BigInt::parse(s).unwrap_or_default();
                let v = Value::big(self.core.heap.bigs.alloc(Big { mark: crate::heap::LIVE, n }));
                let k = self.constant(v);
                self.emit(Op::Const(d, k));
            }
            Expr::Null => {
                self.emit(Op::Null(d));
            }
            Expr::Bool(b) => {
                self.emit(if *b { Op::True(d) } else { Op::False(d) });
            }
            Expr::Hole => {
                self.emit(Op::Undef(d));
            }
            Expr::Regex(p, f) => {
                let i = self.consts.len() as u32;
                let (p, f) = (self.core.atoms.list[p.0 as usize], self.core.atoms.list[f.0 as usize]);
                self.consts.push(p);
                self.consts.push(f);
                self.emit(Op::Regex(d, i));
            }
            Expr::Template(texts, exprs) => {
                let n = exprs.len();
                let base = self.regs_n(n * 2 + 1);
                let mut at = base;
                for (i, t) in texts.iter().enumerate() {
                    if *t != a::EMPTY || i == 0 {
                        let v = self.core.atoms.list[t.0 as usize];
                        let c = self.constant(v);
                        self.emit(Op::Const(at, c));
                        at += 1;
                    }
                    if let Some(e) = exprs.get(i) {
                        self.expr(e, Some(at));
                        self.emit(Op::ToStr(at, at));
                        at += 1;
                    }
                }
                self.emit(Op::Concat(d, base, at - base));
            }
            Expr::Tagged(tag, quasis, exprs, pos) => {
                let base = self.regs_n(3 + exprs.len());
                self.callee(tag, base);
                self.templates.push((quasis.clone(), Cell::new(UNDEFINED)));
                self.emit(Op::Template(base + 2, self.templates.len() as u32 - 1));
                for (i, e) in exprs.iter().enumerate() {
                    self.expr(e, Some(base + 3 + i as R));
                }
                self.place(*pos);
                self.emit(Op::Call(d, base, exprs.len() as u16 + 1));
            }
            Expr::Var(..) | Expr::Seq(_) => {
                self.expr(e, Some(d));
            }
            Expr::Array(list) => {
                // Not in `d` until it is complete: the elements may read what is there.
                let t = self.reg();
                self.emit(Op::Array(t, list.len() as u32));
                self.elements(t, list);
                self.emit(Op::Move(d, t));
            }
            Expr::Object(props) => {
                let t = self.reg();
                self.emit(Op::Object(t));
                self.properties(t, props);
                self.emit(Op::Move(d, t));
            }
            Expr::Func(f) => {
                self.closure(f, Some(d));
            }
            Expr::Class(c) => {
                self.class(c, None, Some(d));
            }
            Expr::Unary(op, e, pos) => self.unary(*op, e, *pos, d),
            Expr::Update(prefix, by, t, pos) => self.update(*prefix, *by, t, *pos, Some(d)),
            Expr::Bin(op, l, r, pos) => self.binary(*op, l, r, *pos, d),
            Expr::Log(op, l, r) => {
                let t = self.reg();
                self.expr(l, Some(t));
                let j = self.emit(match op {
                    LogOp::And => Op::JF(t, 0),
                    LogOp::Or => Op::JT(t, 0),
                    LogOp::Nullish => Op::JNotNullish(t, 0),
                });
                self.expr(r, Some(t));
                self.patch(j);
                self.emit(Op::Move(d, t));
            }
            Expr::Cond(c, yes, no) => {
                let mut f = Vec::new();
                self.jump_unless(c, &mut f);
                self.expr(yes, Some(d));
                let end = self.emit(Op::Jmp(0));
                self.patch_all(f);
                self.expr(no, Some(d));
                self.patch(end);
            }
            Expr::Assign(p, e, pos) => match &**p {
                Pat::Name(n, npos) => self.assign_name(*n, *npos, e, p, Some(d)),
                Pat::Expr(t) => self.assign_member(t, e, *pos, Some(d)),
                p => {
                    let r = self.expr(e, None);
                    // A name in the pattern may be the very variable that is taken apart.
                    let t = self.reg();
                    self.emit(Op::Move(t, r));
                    self.bind(p, t, false);
                    self.emit(Op::Move(d, t));
                }
            },
            Expr::AssignOp(op, t, e, pos) => self.assign_op(*op, t, e, *pos, Some(d)),
            Expr::AssignLog(op, t, e, pos) => {
                let target = self.target(t);
                let l = self.reg();
                match &**t {
                    Expr::Var(n, p) => {
                        self.read(*n, *p, Some(l), false);
                    }
                    _ => self.get_target(t, &target, l),
                }
                let j = self.emit(match op {
                    LogOp::And => Op::JF(l, 0),
                    LogOp::Or => Op::JT(l, 0),
                    LogOp::Nullish => Op::JNotNullish(l, 0),
                });
                self.place(*pos);
                match &**t {
                    Expr::Var(n, p) => {
                        self.named(e, &Pat::Name(*n, *p), Some(l));
                        self.write(*n, *p, l);
                    }
                    _ => {
                        self.expr(e, Some(l));
                        self.assign_to(t, &target, l);
                    }
                }
                self.patch(j);
                self.emit(Op::Move(d, l));
            }
            Expr::Call(f, args, optional, pos) => self.call(f, args, *optional, *pos, d),
            Expr::New(f, args, pos) => {
                let spread = args.iter().any(|a| matches!(a, Expr::Spread(_)));
                let base = self.regs_n(2);
                self.expr(f, Some(base));
                if spread {
                    let t = self.reg();
                    self.emit(Op::Array(t, args.len() as u32));
                    self.elements(t, args);
                    self.place(*pos);
                    self.emit(Op::NewSpread(d, base));
                } else {
                    self.args(args);
                    self.place(*pos);
                    self.emit(Op::New(d, base, args.len() as u16));
                }
            }
            Expr::Member(o, k, optional, pos) => {
                let r = self.expr(o, None);
                self.optional(*optional, r);
                self.place(*pos);
                self.get_prop(d, r, *k);
            }
            Expr::Index(o, i, optional, pos) => {
                let r = if stays(o, i) { self.expr(o, None) } else { self.expr_temp(o) };
                self.optional(*optional, r);
                let i = self.operand(i);
                self.place(*pos);
                self.emit(Op::GetElem(d, r, i));
            }
            Expr::Private(o, k, optional, pos) => {
                let r = self.expr(o, None);
                self.optional(*optional, r);
                let k = self.read(*k, *pos, None, false);
                self.place(*pos);
                self.emit(Op::GetPrivate(d, r, k));
            }
            Expr::SuperMember(..) | Expr::SuperIndex(..) => {
                let t = self.target(e);
                self.get_target(e, &t, d);
            }
            Expr::SuperCall(args, pos) => {
                let base = self.regs_n(2);
                let spread = args.iter().any(|a| matches!(a, Expr::Spread(_)));
                if spread {
                    let t = self.reg();
                    self.emit(Op::Array(t, args.len() as u32));
                    self.elements(t, args);
                } else {
                    self.args(args);
                }
                self.read(a::CALLEE, *pos, Some(base), false);
                self.read(a::NEW_TARGET, *pos, Some(base + 1), false);
                self.place(*pos);
                let r = self.reg();
                self.emit(if spread { Op::SuperSpread(r, base) } else { Op::SuperCall(r, base, args.len() as u16) });
                // `this` may only be set once.
                let (v, _) = self.find(a::THIS);
                let was = self.load(v.loc, a::THIS, false, None);
                let t = self.reg();
                let x = self.reg();
                self.emit(Op::Empty(x));
                self.emit(Op::SEq(t, was, x));
                let ok = self.emit(Op::JT(t, 0));
                let m = self.core.intern_str("!Super constructor may only be called once");
                let m = self.key_const(m);
                self.emit(Op::ThrowConst(m));
                self.patch(ok);
                self.store(v.loc, a::THIS, r);
                self.read(a::CALLEE, *pos, Some(base), false);
                self.emit(Op::RunFields(r, base));
                self.emit(Op::Move(d, r));
            }
            Expr::Chain(e) => {
                self.chains.push(Vec::new());
                self.expr(e, Some(d));
                let list = self.chains.pop().unwrap_or_default();
                let end = self.emit(Op::Jmp(0));
                self.patch_all(list);
                self.emit(Op::Undef(d));
                self.patch(end);
            }
            Expr::Spread(_) | Expr::Cover(..) => {}
            Expr::Yield(e, pos) => {
                let r = match e {
                    Some(e) => self.expr(e, None),
                    None => {
                        let r = self.reg();
                        self.emit(Op::Undef(r));
                        r
                    }
                };
                self.place(*pos);
                if self.func.is_async {
                    let t = self.reg();
                    self.emit(Op::Await(t, r));
                    self.emit(Op::Yield(d, t));
                } else {
                    self.emit(Op::Yield(d, r));
                }
            }
            Expr::YieldStar(e, pos) => {
                // Iterator, `next`, unused, what was sent in, how, the result, and whether that is
                // the end of the generator too.
                let base = self.regs_n(7);
                let v = self.expr(e, None);
                self.place(*pos);
                self.emit(if self.func.is_async { Op::AsyncIter(base, v) } else { Op::Iter(base, v) });
                self.emit(Op::Undef(base + 3));
                self.emit(Op::Int(base + 4, 0));
                let top = self.here();
                self.place(*pos);
                let ret = self.emit(Op::StarCall(base, 0));
                if self.func.is_async {
                    self.emit(Op::Await(base + 5, base + 5));
                }
                let done = self.emit(Op::StarResult(base, 0));
                self.emit(Op::StarYield(base));
                self.jump_back(top);
                // The iterator has no `return`, or has returned: so do we.
                self.patch(ret);
                if self.func.is_async {
                    self.emit(Op::Await(base + 5, base + 5));
                }
                let r = self.reg();
                self.emit(Op::Move(r, base + 5));
                self.exit(Exit::Return, r);
                self.patch(done);
                let go = self.emit(Op::JF(base + 6, 0));
                self.exit(Exit::Return, base + 5);
                self.patch(go);
                self.emit(Op::Move(d, base + 5));
            }
            Expr::Await(e, pos) => {
                let r = self.expr(e, None);
                self.place(*pos);
                self.emit(Op::Await(d, r));
            }
            Expr::PrivateIn(k, e, pos) => {
                let o = self.expr(e, None);
                let k = self.read(*k, *pos, None, false);
                self.place(*pos);
                self.emit(Op::HasPrivate(d, o, k));
            }
            Expr::ImportMeta => {
                self.emit(Op::ImportMeta(d));
            }
            Expr::Import(e, opts, pos) => {
                let r = self.expr_temp(e);
                let o = match opts {
                    Some(o) => self.expr(o, None),
                    None => {
                        let o = self.reg();
                        self.emit(Op::Undef(o));
                        o
                    }
                };
                self.place(*pos);
                self.emit(Op::Import(d, r, o));
            }
        }
    }

    /// After `?.`: nothing more is done if there is nothing there.
    fn optional(&mut self, yes: bool, r: R) {
        if yes {
            let j = self.emit(Op::JNullish(r, 0));
            if self.chains.is_empty() {
                self.chains.push(Vec::new());
            }
            self.chains.last_mut().unwrap().push(j);
        }
    }

    fn elements(&mut self, t: R, list: &[Expr]) {
        for e in list {
            let keep = self.next;
            match e {
                Expr::Hole => {
                    self.emit(Op::PushHole(t));
                }
                Expr::Spread(e) => {
                    let r = self.expr(e, None);
                    self.emit(Op::Spread(t, r));
                }
                e => {
                    let r = self.expr(e, None);
                    self.emit(Op::Push(t, r));
                }
            }
            self.next = keep;
        }
    }
    /// Arguments into the registers that come next.
    fn args(&mut self, args: &[Expr]) {
        for e in args {
            let r = self.reg();
            self.expr(e, Some(r));
        }
    }

    /// A function to call and its `this`, into two registers.
    fn callee(&mut self, f: &Expr, base: R) {
        let keep = self.next;
        match f {
            Expr::Member(o, k, optional, pos) if !k.is_index() => {
                let r = self.expr(o, None);
                self.optional(*optional, r);
                self.place(*pos);
                let s = self.site(*k, How::Get);
                self.emit(Op::GetMethod(base, r, s));
            }
            Expr::Index(o, i, optional, pos) => {
                let r = if stays(o, i) { self.expr(o, None) } else { self.expr_temp(o) };
                self.optional(*optional, r);
                let i = self.expr(i, None);
                self.place(*pos);
                self.emit(Op::GetElemMethod(base, r, i));
            }
            Expr::Private(o, k, optional, pos) => {
                let r = self.expr(o, None);
                self.optional(*optional, r);
                let k = self.read(*k, *pos, None, false);
                self.place(*pos);
                self.emit(Op::GetPrivate(base, r, k));
                self.emit(Op::Move(base + 1, r));
            }
            Expr::SuperMember(..) | Expr::SuperIndex(..) => {
                self.expr(f, Some(base));
                self.read(a::THIS, 0, Some(base + 1), false);
            }
            Expr::Chain(e) => {
                self.chains.push(Vec::new());
                self.callee(e, base);
                let list = self.chains.pop().unwrap_or_default();
                let end = self.emit(Op::Jmp(0));
                self.patch_all(list);
                self.emit(Op::Undef(base));
                self.emit(Op::Undef(base + 1));
                self.patch(end);
            }
            Expr::Var(n, pos) => {
                let (_, asks) = self.find(*n);
                if asks.iter().any(|a| a.1) {
                    // Functions found in the object of a `with` are its methods.
                    let ends = self.ask(&asks, *n, |c, o, with| {
                        let s = c.site(*n, How::Get);
                        if with {
                            c.emit(Op::GetMethod(base, o, s));
                        } else {
                            c.emit(Op::GetProp(base, o, s));
                            c.emit(Op::Undef(base + 1));
                        }
                    });
                    self.place(*pos);
                    let (v, _) = self.find(*n);
                    self.load(v.loc, *n, v.early, Some(base));
                    self.emit(Op::Undef(base + 1));
                    self.patch_all(ends);
                } else {
                    self.read(*n, *pos, Some(base), false);
                    self.emit(Op::Undef(base + 1));
                }
            }
            _ => {
                self.expr(f, Some(base));
                self.emit(Op::Undef(base + 1));
            }
        }
        self.next = keep;
    }

    fn call(&mut self, f: &Expr, args: &[Expr], optional: bool, pos: Pos, d: R) {
        let base = self.regs_n(2);
        self.callee(f, base);
        self.optional(optional, base);
        if args.iter().any(|a| matches!(a, Expr::Spread(_))) {
            let t = self.reg();
            self.emit(Op::Array(t, args.len() as u32));
            self.elements(t, args);
            self.place(pos);
            self.emit(Op::CallSpread(d, base));
            return;
        }
        self.args(args);
        self.place(pos);
        if matches!(f, Expr::Var(a::EVAL, _)) && !optional {
            // The machine needs to know from where: the scope, and the cell with its variables.
            let k = self.constant(Value::int(self.scope as i32));
            let env = self.env;
            self.emit(Op::Eval(d, base, args.len() as u16));
            self.emit(Op::Const(env, k));
            return;
        }
        self.emit(Op::Call(d, base, args.len() as u16));
    }

    fn unary(&mut self, op: UnOp, e: &Expr, pos: Pos, d: R) {
        match op {
            UnOp::TypeOf => {
                let r = match e {
                    Expr::Var(n, p) => self.read(*n, *p, None, true),
                    e => self.expr(e, None),
                };
                self.emit(Op::TypeOf(d, r));
            }
            UnOp::Void => {
                self.effect(e);
                self.emit(Op::Undef(d));
            }
            UnOp::Delete => self.delete(e, pos, d),
            _ => {
                let r = self.expr(e, None);
                self.place(pos);
                self.emit(match op {
                    UnOp::Neg => Op::Neg(d, r),
                    UnOp::Plus => Op::Plus(d, r),
                    UnOp::Not => Op::Not(d, r),
                    _ => Op::BitNot(d, r),
                });
            }
        }
    }

    fn delete(&mut self, e: &Expr, pos: Pos, d: R) {
        match e {
            Expr::Member(o, k, optional, _) => {
                let r = self.expr(o, None);
                self.optional(*optional, r);
                let i = self.reg();
                self.load_key(*k, i);
                self.place(pos);
                self.emit(Op::DelElem(d, r, i));
            }
            Expr::Index(o, i, optional, _) => {
                let r = if stays(o, i) { self.expr(o, None) } else { self.expr_temp(o) };
                self.optional(*optional, r);
                let i = self.expr(i, None);
                self.place(pos);
                self.emit(Op::DelElem(d, r, i));
            }
            Expr::Chain(e) => {
                self.chains.push(Vec::new());
                self.delete(e, pos, d);
                let list = self.chains.pop().unwrap_or_default();
                let end = self.emit(Op::Jmp(0));
                self.patch_all(list);
                self.emit(Op::True(d));
                self.patch(end);
            }
            Expr::SuperMember(..) | Expr::SuperIndex(..) => {
                self.read(a::THIS, pos, None, false);
                let m = self.core.intern_str("!Unsupported reference to 'super'");
                let m = self.key_const(m);
                self.emit(Op::ThrowConst(m));
            }
            Expr::Var(n, _) if *n != a::THIS => {
                let (v, asks) = self.find(*n);
                let k = self.key_const(*n);
                let ends = self.ask(&asks, *n, |c, o, _| {
                    let i = c.reg();
                    c.load_key(*n, i);
                    c.emit(Op::DelElem(d, o, i));
                });
                if matches!(v.loc, Loc::Global) {
                    self.emit(Op::DelName(d, k));
                } else {
                    self.emit(Op::False(d));
                }
                self.patch_all(ends);
            }
            e => {
                self.effect(e);
                self.emit(Op::True(d));
            }
        }
    }

    fn update(&mut self, prefix: bool, by: i32, t: &Expr, pos: Pos, d: Option<R>) {
        let step = |d: R, r: R| if by > 0 { Op::Inc(d, r) } else { Op::Dec(d, r) };
        if let Expr::Var(n, npos) = t {
            let r = self.read(*n, *npos, None, false);
            let (v, asks) = self.find(*n);
            self.place(pos);
            if let (Loc::Reg(own), true, false) = (v.loc, asks.is_empty(), matches!(v.kind, Kind::Const | Kind::FuncName)) {
                match d {
                    Some(d) if !prefix && d != own => {
                        self.emit(if by > 0 { Op::PostInc(d, own) } else { Op::PostDec(d, own) });
                    }
                    Some(d) if !prefix => {
                        // `x = x++` puts the old value back.
                        let t = self.reg();
                        self.emit(Op::ToNumeric(t, r));
                        self.emit(Op::Move(d, t));
                    }
                    _ => {
                        self.emit(step(own, r));
                        if let Some(d) = d.filter(|&d| d != own) {
                            self.emit(Op::Move(d, own));
                        }
                    }
                }
                return;
            }
            let x = self.reg();
            if prefix {
                self.emit(step(x, r));
                self.write(*n, *npos, x);
                if let Some(d) = d {
                    self.emit(Op::Move(d, x));
                }
            } else {
                let o = self.reg();
                self.emit(Op::ToNumeric(o, r));
                self.emit(step(x, o));
                self.write(*n, *npos, x);
                if let Some(d) = d {
                    self.emit(Op::Move(d, o));
                }
            }
            return;
        }
        let target = self.target_for(t, Keep::Never);
        let x = self.reg();
        self.place(pos);
        self.get_target(t, &target, x);
        if !prefix {
            self.emit(Op::ToNumeric(x, x));
        }
        let y = self.reg();
        self.emit(step(y, x));
        self.assign_to(t, &target, y);
        if let Some(d) = d {
            self.emit(Op::Move(d, if prefix { y } else { x }));
        }
    }

    fn binary(&mut self, op: BinOp, l: &Expr, r: &Expr, pos: Pos, d: R) {
        if let Some(n) = small(r) {
            let a = self.expr(l, None);
            if let Some(o) = imm(op, d, a, n) {
                self.place(pos);
                self.emit(o);
                return;
            }
            let b = self.expr(r, None);
            self.place(pos);
            self.emit(bin(op, d, a, b));
            return;
        }
        let (a, b) = self.pair(l, r);
        self.place(pos);
        self.emit(bin(op, d, a, b));
    }

    // Targets of assignments that are not names.

    fn target(&mut self, e: &Expr) -> Target {
        self.target_for(e, Keep::Always)
    }
    /// Evaluate what an assignment needs before the value: the object and the key. `keep`: the
    /// value may change variables, so they are put aside.
    fn target_for(&mut self, e: &Expr, keep: Keep) -> Target {
        match e {
            Expr::Member(o, k, _, pos) => {
                let r = if keep.temp(o) { self.expr_temp(o) } else { self.expr(o, None) };
                if k.is_index() {
                    let i = self.reg();
                    self.load_key(*k, i);
                    return Target::Elem(r, i, *pos);
                }
                Target::Prop(r, *k, *pos)
            }
            Expr::Index(o, i, _, pos) => {
                let r = if keep.temp(o) || !stays(o, i) { self.expr_temp(o) } else { self.expr(o, None) };
                let i = if keep.temp(i) { self.expr_temp(i) } else { self.expr(i, None) };
                Target::Elem(r, i, *pos)
            }
            Expr::Private(o, k, _, pos) => {
                let r = if keep.temp(o) { self.expr_temp(o) } else { self.expr(o, None) };
                let k = self.read(*k, *pos, None, false);
                Target::Private(r, k, *pos)
            }
            Expr::SuperMember(k, pos) => {
                let base = self.regs_n(4);
                self.read(a::THIS, *pos, Some(base + 2), false);
                self.read(a::HOME, *pos, Some(base), false);
                self.load_key(*k, base + 1);
                Target::Super(base, *pos)
            }
            Expr::SuperIndex(e, pos) => {
                let base = self.regs_n(4);
                self.read(a::THIS, *pos, Some(base + 2), false);
                self.expr(e, Some(base + 1));
                self.read(a::HOME, *pos, Some(base), false);
                Target::Super(base, *pos)
            }
            Expr::Var(n, pos) => Target::Name(*n, *pos),
            e => {
                // A call: do it, then say that it cannot be assigned to.
                self.effect(e);
                let m = self.core.intern_str("&Invalid left-hand side in assignment");
                let m = self.key_const(m);
                self.emit(Op::ThrowConst(m));
                Target::None
            }
        }
    }
    fn get_target(&mut self, _: &Expr, t: &Target, d: R) {
        match *t {
            Target::Prop(o, k, pos) => {
                self.place(pos);
                self.get_prop(d, o, k);
            }
            Target::Elem(o, i, pos) => {
                self.place(pos);
                self.emit(Op::GetElem(d, o, i));
            }
            Target::Private(o, k, pos) => {
                self.place(pos);
                self.emit(Op::GetPrivate(d, o, k));
            }
            Target::Super(base, pos) => {
                self.place(pos);
                self.emit(Op::GetSuper(d, base));
            }
            Target::Name(n, pos) => {
                self.read(n, pos, Some(d), false);
            }
            Target::None => {}
        }
    }
    fn assign_to(&mut self, _: &Expr, t: &Target, r: R) {
        match *t {
            Target::Prop(o, k, pos) => {
                self.place(pos);
                let s = self.site(k, How::Set);
                self.emit(Op::SetProp(o, r, s));
            }
            Target::Elem(o, i, pos) => {
                self.place(pos);
                self.emit(Op::SetElem(o, i, r));
            }
            Target::Private(o, k, pos) => {
                self.place(pos);
                self.emit(Op::SetPrivate(o, k, r));
            }
            Target::Super(base, pos) => {
                self.place(pos);
                self.emit(Op::Move(base + 3, r));
                self.emit(Op::SetSuper(base));
            }
            Target::Name(n, pos) => self.write(n, pos, r),
            Target::None => {}
        }
    }

    // Objects and classes.

    fn properties(&mut self, t: R, props: &[Prop]) {
        for p in props {
            let keep = self.next;
            if p.kind == PropKind::Spread {
                let r = self.expr(&p.value, None);
                self.emit(Op::CopyProps(t, r));
                self.next = keep;
                continue;
            }
            if p.kind == PropKind::Proto {
                let r = self.expr(&p.value, None);
                self.emit(Op::SetProto(t, r));
                self.next = keep;
                continue;
            }
            match &p.key {
                PropKey::Name(k) => {
                    if matches!(p.kind, PropKind::Get | PropKind::Set) {
                        let i = self.reg();
                        self.load_key(*k, i);
                        let f = self.expr(&p.value, None);
                        self.emit(Op::SetHome(f, t));
                        self.emit(Op::SetName(f, i, if p.kind == PropKind::Get { 1 } else { 2 }));
                        self.emit(if p.kind == PropKind::Get { Op::DefGet(t, i, f) } else { Op::DefSet(t, i, f) });
                    } else {
                        let r = self.named(&p.value, &Pat::Name(*k, 0), None);
                        if p.kind == PropKind::Method {
                            self.emit(Op::SetHome(r, t));
                        }
                        let s = self.site(*k, How::Define);
                        self.emit(Op::DefProp(t, r, s));
                    }
                }
                PropKey::Computed(e) => {
                    let i = self.expr_temp(e);
                    self.emit(Op::ToKey(i, i));
                    let r = self.expr(&p.value, None);
                    if p.kind != PropKind::Value {
                        self.emit(Op::SetHome(r, t));
                    }
                    let prefix = match p.kind {
                        PropKind::Get => 1,
                        PropKind::Set => 2,
                        _ => 0,
                    };
                    if nameless(&p.value) {
                        self.emit(Op::SetName(r, i, prefix));
                    }
                    self.emit(match p.kind {
                        PropKind::Get => Op::DefGet(t, i, r),
                        PropKind::Set => Op::DefSet(t, i, r),
                        _ => Op::DefElem(t, i, r),
                    });
                }
                PropKey::Private(_) => {}
            }
            self.next = keep;
        }
    }

    fn class(&mut self, c: &ClassDef, name: Option<Key>, d: Option<R>) -> R {
        let d = self.to(d);
        let keep = self.next;
        let own_name = c.name.filter(|&n| n != a::STAR_DEFAULT);
        let name = own_name.or(if c.name.is_some() { Some(a::DEFAULT) } else { name });
        let old = self.enter(c.scope);
        let p = self.program.clone();
        // Each evaluation of the class has its own private names.
        for (i, v) in p.scopes[c.scope as usize].vars.iter().enumerate() {
            if v.kind == Kind::Private {
                let r = self.reg();
                let k = self.key_const(v.name);
                self.emit(Op::Const(r, k));
                self.emit(Op::PrivateName(r, r));
                match v.slot {
                    Some(n) => {
                        self.emit(Op::SetEnv(self.env, n as u16, r));
                    }
                    None => {
                        self.emit(Op::Move(self.regs[&(c.scope, i as u32)], r));
                    }
                }
            }
        }
        // The class, its prototype, the parent and the constructor.
        let base = self.regs_n(4);
        match &c.parent {
            Some(e) => {
                self.place(c.start);
                self.expr(e, Some(base + 2));
            }
            None => {
                self.emit(Op::Empty(base + 2));
            }
        }
        let ctor = match &c.ctor {
            Some(f) => f.clone(),
            None => Rc::new(default_ctor(c)),
        };
        if let Some(n) = name {
            let _ = ctor.name.set(n);
        }
        self.closure(&ctor, Some(base + 3));
        self.place(c.start);
        self.emit(Op::Class(base, base + 2, base + 3));
        for m in &c.members {
            let keep = self.next;
            let on = if m.fixed { base } else { base + 1 };
            let key = match &m.key {
                PropKey::Computed(e) => {
                    let i = self.expr_temp(e);
                    self.emit(Op::ToKey(i, i));
                    Some(i)
                }
                PropKey::Name(k) => {
                    let i = self.reg();
                    self.load_key(*k, i);
                    Some(i)
                }
                PropKey::Private(k) => {
                    let i = self.reg();
                    self.load_key(*k, i);
                    Some(i)
                }
            };
            let i = key.unwrap_or(0);
            if m.kind == MemberKind::Key {
                self.init_var(m.var, i);
                self.next = keep;
                continue;
            }
            let Some(f) = &m.func else { continue };
            let r = self.closure(f, None);
            self.emit(Op::SetHome(r, on));
            let prefix = match m.kind {
                MemberKind::Get => 1,
                MemberKind::Set => 2,
                _ => 0,
            };
            if f.name.get().is_none() {
                self.emit(Op::SetName(r, i, prefix));
            }
            if matches!(m.key, PropKey::Private(_)) {
                self.init_var(m.var, r);
            } else {
                self.emit(match m.kind {
                    MemberKind::Get => Op::DefGetH(on, i, r),
                    MemberKind::Set => Op::DefSetH(on, i, r),
                    _ => Op::DefMethod(on, i, r),
                });
            }
            self.next = keep;
        }
        if let Some(n) = own_name {
            // Seen from inside, the class is named by a variable that cannot change.
            let i = p.scopes[c.scope as usize].map[&n];
            match p.scopes[c.scope as usize].vars[i as usize].slot {
                Some(s) => {
                    self.emit(Op::SetEnv(self.env, s as u16, base));
                }
                None => {
                    self.emit(Op::Move(self.regs[&(c.scope, i)], base));
                }
            }
        }
        if let Some(f) = &c.init {
            let r = self.closure(f, None);
            self.emit(Op::SetHome(r, base + 1));
            self.emit(Op::SetFields(base, r));
        }
        if let Some(f) = &c.fixed_init {
            let r = self.regs_n(2);
            self.closure(f, Some(r));
            self.emit(Op::SetHome(r, base));
            self.emit(Op::Move(r + 1, base));
            self.emit(Op::Call(r, r, 0));
        }
        self.leave(old);
        self.emit(Op::Move(d, base));
        self.next = keep;
        d
    }
}

enum Target {
    Name(Key, Pos),
    Prop(R, Key, Pos),
    Elem(R, R, Pos),
    Private(R, R, Pos),
    /// Home object, key, `this`, and room for the value.
    Super(R, Pos),
    None,
}

/// The constructor of a class that does not write one.
fn default_ctor(c: &ClassDef) -> Func {
    Func {
        name: OnceCell::new(),
        kind: if c.parent.is_some() { FuncKind::DerivedCtor } else { FuncKind::Ctor },
        is_async: false,
        is_gen: false,
        strict: true,
        params: Vec::new(),
        rest: None,
        length: 0,
        scope: ScopeId::MAX,
        body_scope: ScopeId::MAX,
        body: Vec::new(),
        value: None,
        start: c.start,
        end: c.end,
    }
}

/// A number that fits in an instruction.
fn small(e: &Expr) -> Option<i16> {
    match e {
        Expr::Num(n) if *n as i16 as f64 == *n && !(*n == 0.0 && n.is_sign_negative()) => Some(*n as i16),
        _ => None,
    }
}

fn imm(op: BinOp, d: R, a: R, n: i16) -> Option<Op> {
    Some(match op {
        BinOp::Add => Op::AddI(d, a, n),
        BinOp::Sub => Op::SubI(d, a, n),
        BinOp::Mul => Op::MulI(d, a, n),
        BinOp::BitAnd => Op::AndI(d, a, n),
        BinOp::BitOr => Op::OrI(d, a, n),
        BinOp::Shl => Op::ShlI(d, a, n),
        BinOp::Shr => Op::ShrI(d, a, n),
        BinOp::UShr => Op::UShrI(d, a, n),
        _ => return None,
    })
}

fn bin(op: BinOp, d: R, a: R, b: R) -> Op {
    match op {
        BinOp::Add => Op::Add(d, a, b),
        BinOp::Sub => Op::Sub(d, a, b),
        BinOp::Mul => Op::Mul(d, a, b),
        BinOp::Div => Op::Div(d, a, b),
        BinOp::Mod => Op::Mod(d, a, b),
        BinOp::Exp => Op::Exp(d, a, b),
        BinOp::BitAnd => Op::BitAnd(d, a, b),
        BinOp::BitOr => Op::BitOr(d, a, b),
        BinOp::BitXor => Op::BitXor(d, a, b),
        BinOp::Shl => Op::Shl(d, a, b),
        BinOp::Shr => Op::Shr(d, a, b),
        BinOp::UShr => Op::UShr(d, a, b),
        BinOp::Eq => Op::Eq(d, a, b),
        BinOp::Ne => Op::Ne(d, a, b),
        BinOp::SEq => Op::SEq(d, a, b),
        BinOp::SNe => Op::SNe(d, a, b),
        BinOp::Lt => Op::Lt(d, a, b),
        BinOp::Le => Op::Le(d, a, b),
        BinOp::Gt => Op::Gt(d, a, b),
        BinOp::Ge => Op::Ge(d, a, b),
        BinOp::In => Op::In(d, a, b),
        BinOp::InstanceOf => Op::InstanceOf(d, a, b),
    }
}
